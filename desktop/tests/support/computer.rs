//! L'ordinateur d'une personne : ce qui reste quand l'application se ferme.

use std::{
    cell::Cell,
    collections::HashMap,
    fs, io,
    path::PathBuf,
    process,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

use easyactions_desktop::{
    config::{AddressProblem, Folders, Preferences, ServerAddress},
    screens::frame::Startup,
    sign_in::SecretStore,
};
use gpui_kit::{App, Pixels, Result, Size, Task, TestAppContext};

use super::{
    TemporaryFolder,
    app::{FULL, TestApp},
    fake_server::FakeServer,
};

type Secrets = HashMap<String, String>;

/// Le stockage de secrets d'un ordinateur de test. Comme le vrai, il va au bout d'un ordre reçu, même si
/// l'application n'attend plus sa réponse.
#[derive(Default)]
pub struct Vault {
    content: Arc<Mutex<Secrets>>,
    /// `false` : aucun stockage de secrets, tout est refusé.
    is_missing: Cell<bool>,
    /// Le temps que met la personne à le déverrouiller.
    locked_for: Cell<Duration>,
}

impl Vault {
    pub fn holding(server: &FakeServer, cookie: &str) -> Rc<Self> {
        let vault = Rc::new(Self::default());
        vault.put(server, cookie);
        vault
    }

    pub fn missing() -> Rc<Self> {
        let vault = Rc::new(Self::default());
        vault.is_missing.set(true);
        vault
    }

    /// Il répondait, il ne répond plus.
    pub fn break_down(&self) {
        self.is_missing.set(true);
    }

    pub fn lock_for(&self, time: Duration) {
        self.locked_for.set(time);
    }

    pub fn put(&self, server: &FakeServer, cookie: &str) {
        let key = server.address().origin().to_owned();
        self.content.lock().unwrap().insert(key, cookie.to_owned());
    }

    pub fn held(&self, server: &FakeServer) -> Option<String> {
        let content = self.content.lock().unwrap();
        content.get(server.address().origin()).cloned()
    }

    /// Le temps qu'il se déverrouille, puis `act`.
    fn once_unlocked<T: Send + 'static>(
        &self,
        cx: &App,
        act: impl FnOnce(&mut Secrets) -> T + Send + 'static,
    ) -> Task<Result<T>> {
        if self.is_missing.get() {
            return Task::ready(Err(io::Error::other("no secret storage").into()));
        }
        let executor = cx.background_executor();
        let unlocking = executor.timer(self.locked_for.get());
        let content = self.content.clone();
        executor.spawn(async move {
            unlocking.await;
            Ok(act(&mut content.lock().unwrap()))
        })
    }

    fn obey(
        &self,
        cx: &App,
        order: impl FnOnce(&mut Secrets) + Send + 'static,
    ) -> Task<Result<()>> {
        self.once_unlocked(cx, order).detach();
        self.once_unlocked(cx, |_| ())
    }
}

impl SecretStore for Vault {
    fn read(&self, server: &ServerAddress, cx: &App) -> Task<Result<Option<String>>> {
        let key = server.origin().to_owned();
        self.once_unlocked(cx, move |secrets| secrets.get(&key).cloned())
    }

    fn write(&self, server: &ServerAddress, cookie: &str, cx: &App) -> Task<Result<()>> {
        let (key, cookie) = (server.origin().to_owned(), cookie.to_owned());
        self.obey(cx, move |secrets| drop(secrets.insert(key, cookie)))
    }

    fn delete(&self, server: &ServerAddress, cx: &App) -> Task<Result<()>> {
        let key = server.origin().to_owned();
        self.obey(cx, move |secrets| drop(secrets.remove(&key)))
    }
}

/// Ce qui reste sur l'ordinateur quand l'application se ferme.
pub struct Computer {
    pub vault: Rc<Vault>,
    folder: Rc<TemporaryFolder>,
    /// `false` : la personne n'a pas de dossier à elle, comme un programme lancé par le système.
    has_home: bool,
}

impl Computer {
    pub fn new() -> Self {
        Self::with(Rc::default())
    }

    pub fn with(vault: Rc<Vault>) -> Self {
        Self {
            vault,
            folder: Rc::new(TemporaryFolder::new()),
            has_home: true,
        }
    }

    /// Quelqu'un s'y est déjà connecté à ce serveur.
    pub fn signed_in(server: &FakeServer) -> Self {
        Self::with(Vault::holding(server, "pipliner_session=kept-session"))
    }

    pub fn without_home() -> Self {
        Self {
            has_home: false,
            ..Self::new()
        }
    }

    fn folders(&self) -> Folders {
        Folders {
            settings_file: self.folder.path().join("env"),
            memory_file: self.folder.path().join("desktop.json"),
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.folders().settings_file
    }

    pub fn remembered(&self) -> Preferences {
        Preferences::load(&self.folders().memory_file)
    }

    /// Le fichier tel quel, pour y chercher ce qui ne doit pas y être.
    pub fn memory_text(&self) -> String {
        fs::read_to_string(self.folders().memory_file).unwrap_or_default()
    }

    /// Rend la mémoire impossible à réécrire, comme un disque plein : seul l'effacement marche encore.
    pub fn forbid_writing(&self) {
        let draft = format!("desktop.{}.tmp", process::id());
        fs::create_dir(self.folder.path().join(draft)).expect("a folder in the draft's place");
    }

    pub fn remember(&self, preferences: &Preferences) {
        preferences
            .save(&self.folders().memory_file)
            .expect("the memory file");
    }

    pub fn open_app<'a>(&self, server: &FakeServer, cx: &'a mut TestAppContext) -> TestApp<'a> {
        self.open_app_at(Ok(server.address()), cx)
    }

    pub fn open_app_at<'a>(
        &self,
        address: Result<ServerAddress, AddressProblem>,
        cx: &'a mut TestAppContext,
    ) -> TestApp<'a> {
        TestApp::open(self.startup(address), FULL, self.folder.clone(), cx)
    }

    pub fn open_app_sized<'a>(
        &self,
        server: &FakeServer,
        window_size: Size<Pixels>,
        cx: &'a mut TestAppContext,
    ) -> TestApp<'a> {
        let startup = self.startup(Ok(server.address()));
        TestApp::open(startup, window_size, self.folder.clone(), cx)
    }

    pub fn startup(&self, address: Result<ServerAddress, AddressProblem>) -> Startup {
        Startup {
            address,
            folders: self.has_home.then(|| self.folders()),
            secrets: self.vault.clone(),
        }
    }
}
