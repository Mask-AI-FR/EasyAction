//! Un vrai serveur HTTP sur un port libre de cet ordinateur : il répond ce que le test lui dit, et
//! retient ce qu'il a reçu. Aucun test ne parle à un autre serveur.

use std::{
    collections::{HashMap, VecDeque},
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use easyactions_desktop::config::ServerAddress;
use serde_json::{Value, json};

#[derive(Clone, Debug)]
pub struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
    /// Coupe la connexion au lieu de répondre.
    is_cut: bool,
}

impl Answer {
    fn new(status: u16, kind: &str, body: String) -> Self {
        let headers = vec![("Content-Type".to_owned(), kind.to_owned())];
        Self {
            status,
            headers,
            body,
            is_cut: false,
        }
    }

    pub fn json(body: Value) -> Self {
        Self::new(200, "application/json", body.to_string())
    }

    pub fn html(status: u16) -> Self {
        Self::new(
            status,
            "text/html",
            "<!doctype html><title>Something else</title>".to_owned(),
        )
    }

    /// `204`, sans corps.
    pub fn done() -> Self {
        Self::new(204, "text/plain", String::new())
    }

    /// Un refus d'EasyActions, dans la forme de `ApiErrorBody`.
    pub fn refused(status: u16, code: &str) -> Self {
        Self::refused_with(
            status,
            json!({ "code": code, "message": "Not for the screen" }),
        )
    }

    pub fn refused_with(status: u16, detail: Value) -> Self {
        Self::new(
            status,
            "application/json",
            json!({ "detail": detail }).to_string(),
        )
    }

    pub fn cut() -> Self {
        Self {
            is_cut: true,
            ..Self::done()
        }
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

#[derive(Clone, Debug)]
pub struct Call {
    /// `GET /api/orgs`, avec la question telle qu'elle est arrivée.
    pub route: String,
    /// Noms en minuscules.
    pub headers: HashMap<String, String>,
    pub body: String,
    /// Numéro de la connexion qui l'a apporté.
    pub connection: usize,
}

impl Call {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("a JSON body")
    }
}

#[derive(Default)]
struct Shared {
    answers: Mutex<HashMap<String, Answer>>,
    /// Réponses servies une seule fois, avant celle qui reste.
    next_answers: Mutex<HashMap<String, VecDeque<Answer>>>,
    calls: Mutex<Vec<Call>>,
    connections: AtomicUsize,
    is_stopping: AtomicBool,
}

pub struct FakeServer {
    port: u16,
    shared: Arc<Shared>,
    listening: Option<JoinHandle<()>>,
}

impl FakeServer {
    pub fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a free port");
        let port = listener.local_addr().expect("its address").port();
        let shared = Arc::<Shared>::default();
        let listening = Some(listen(listener, shared.clone()));
        Self {
            port,
            shared,
            listening,
        }
    }

    pub fn address(&self) -> ServerAddress {
        ServerAddress::parse(&format!("http://127.0.0.1:{}", self.port)).expect("its address")
    }

    /// `route` : `GET /api/orgs`. Avec une question, elle ne vaut que pour cette question-là.
    pub fn answer(&self, route: &str, answer: Answer) {
        self.shared
            .answers
            .lock()
            .unwrap()
            .insert(route.to_owned(), answer);
    }

    pub fn answer_once(&self, route: &str, answer: Answer) {
        self.shared
            .next_answers
            .lock()
            .unwrap()
            .entry(route.to_owned())
            .or_default()
            .push_back(answer);
    }

    pub fn calls(&self) -> Vec<Call> {
        self.shared.calls.lock().unwrap().clone()
    }

    /// Les appels d'une route, quelle que soit leur question.
    pub fn calls_to(&self, route: &str) -> Vec<Call> {
        let is_it = |call: &Call| without_question(&call.route) == route || call.route == route;
        self.calls().into_iter().filter(is_it).collect()
    }

    pub fn forget_calls(&self) {
        self.shared.calls.lock().unwrap().clear();
    }

    /// Plus personne n'écoute, et les connexions ouvertes sont coupées.
    pub fn stop(&mut self) {
        let Some(listening) = self.listening.take() else {
            return;
        };
        self.shared.is_stopping.store(true, Ordering::SeqCst);
        // Réveille l'attente d'une connexion.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
        listening.join().expect("the server's thread");
    }

    pub fn start_again(&mut self) {
        self.shared.is_stopping.store(false, Ordering::SeqCst);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, self.port)).expect("the same port");
        self.listening = Some(listen(listener, self.shared.clone()));
    }
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn listen(listener: TcpListener, shared: Arc<Shared>) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut conversations = Vec::new();
        for stream in listener.incoming() {
            if shared.is_stopping.load(Ordering::SeqCst) {
                break;
            }
            let shared = shared.clone();
            conversations.push(thread::spawn(move || {
                converse(stream.expect("a connection"), &shared)
            }));
        }
        for conversation in conversations {
            conversation.join().expect("a connection's thread");
        }
    })
}

/// Garde la connexion ouverte entre deux appels, comme un vrai serveur.
fn converse(stream: TcpStream, shared: &Shared) {
    let connection = shared.connections.fetch_add(1, Ordering::SeqCst);
    stream
        .set_read_timeout(Some(Duration::from_millis(20)))
        .expect("a timeout");
    let mut reader = BufReader::new(stream.try_clone().expect("the same connection"));
    while let Some(call) = read_call(&mut reader, connection, shared) {
        let answer = answer_for(&call, shared);
        shared.calls.lock().unwrap().push(call);
        if answer.is_cut || write_answer(&stream, &answer).is_err() {
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

fn answer_for(call: &Call, shared: &Shared) -> Answer {
    let mut next_answers = shared.next_answers.lock().unwrap();
    let answers = shared.answers.lock().unwrap();
    for route in [call.route.as_str(), &without_question(&call.route)] {
        let once = next_answers.get_mut(route).and_then(VecDeque::pop_front);
        if let Some(answer) = once.or_else(|| answers.get(route).cloned()) {
            return answer;
        }
    }
    Answer::refused(404, "not_found")
}

fn without_question(route: &str) -> String {
    route.split('?').next().unwrap_or_default().to_owned()
}

/// `None` : connexion fermée, ou serveur arrêté.
fn read_call(
    reader: &mut BufReader<TcpStream>,
    connection: usize,
    shared: &Shared,
) -> Option<Call> {
    let first = read_line(reader, shared)?;
    let mut words = first.split(' ');
    let route = format!("{} {}", words.next()?, words.next()?);
    let mut headers = HashMap::new();
    loop {
        let line = read_line(reader, shared)?;
        let Some((name, value)) = line.split_once(':') else {
            break;
        };
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    let length = headers
        .get("content-length")
        .and_then(|text| text.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(5)))
        .ok()?;
    reader.read_exact(&mut body).ok()?;
    reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(20)))
        .ok()?;
    Some(Call {
        route,
        headers,
        body: String::from_utf8(body).ok()?,
        connection,
    })
}

fn read_line(reader: &mut BufReader<TcpStream>, shared: &Shared) -> Option<String> {
    let mut line = String::new();
    loop {
        match reader.read_line(&mut line) {
            Ok(0) => return None,
            Ok(_) => return Some(line.trim_end().to_owned()),
            Err(error) if is_only_waiting(&error) && !shared.is_stopping.load(Ordering::SeqCst) => {
            }
            Err(_) => return None,
        }
    }
}

fn is_only_waiting(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

fn write_answer(mut stream: &TcpStream, answer: &Answer) -> io::Result<()> {
    let mut text = format!("HTTP/1.1 {} Test\r\n", answer.status);
    for (name, value) in &answer.headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    if answer.status != 204 {
        text.push_str(&format!("Content-Length: {}\r\n", answer.body.len()));
    }
    text.push_str("\r\n");
    text.push_str(&answer.body);
    stream.write_all(text.as_bytes())
}
