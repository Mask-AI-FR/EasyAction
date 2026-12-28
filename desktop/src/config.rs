//! L'adresse du serveur, et ce que l'application retient d'une fois à l'autre.
//!
//! Aucun secret ici : la session vit dans le stockage de secrets du système (`sign_in.rs`).

use std::{
    collections::BTreeMap,
    fs::{self, DirBuilder, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process,
};

use serde::{Deserialize, Serialize};
use ureq::{Proxy, http::Uri};

/// Le nom commun à l'environnement et au fichier de réglages du serveur.
const ADDRESS_VARIABLE: &str = "APP_ORIGIN";
/// Valeur à remplacer dans `.env.example` : la laisser équivaut à ne rien écrire.
const PLACEHOLDER: &str = "<TO_PROVIDE>";

/// Cet ordinateur, comme il s'écrit dans une adresse.
const THIS_COMPUTER: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

/// Adresse du serveur, écrite comme un navigateur l'écrit : le serveur compare l'en-tête `Origin`
/// lettre pour lettre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerAddress {
    origin: String,
    is_on_this_computer: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressProblem {
    Missing,
    NotAnAddress,
    /// La session circulerait en clair sur le réseau.
    NotSecure,
}

impl ServerAddress {
    /// Même règle que le serveur (`server/schemas/env.schema.ts`) : https partout, http seulement vers
    /// cet ordinateur, et rien après l'hôte.
    pub fn parse(text: &str) -> Result<Self, AddressProblem> {
        let text = text.trim();
        if text.is_empty() || text == PLACEHOLDER {
            return Err(AddressProblem::Missing);
        }
        let Parts { scheme, host, port } = Parts::of(text).ok_or(AddressProblem::NotAnAddress)?;
        let is_on_this_computer = THIS_COMPUTER.contains(&host.as_str());
        if scheme == "http" && !is_on_this_computer {
            return Err(AddressProblem::NotSecure);
        }
        // Un navigateur n'écrit jamais le port habituel.
        let is_usual = matches!((scheme, port), ("https", Some(443)) | ("http", Some(80)));
        let port = port
            .filter(|_| !is_usual)
            .map(|port| format!(":{port}"))
            .unwrap_or_default();
        Ok(Self {
            origin: format!("{scheme}://{host}{port}"),
            is_on_this_computer,
        })
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Adresse d'une page du site ; `path` commence par `/`.
    pub fn page(&self, path: &str) -> String {
        format!("{}{path}", self.origin)
    }

    /// Le relais du réseau (`HTTPS_PROXY`…) par lequel joindre ce serveur. Jamais pour cet ordinateur,
    /// comme dans un navigateur : le relais ne sait pas y revenir, et lirait en clair le cookie de session.
    pub fn proxy(&self) -> Option<Proxy> {
        if self.is_on_this_computer {
            return None;
        }
        Proxy::try_from_env()
    }
}

struct Parts {
    scheme: &'static str,
    host: String,
    port: Option<u16>,
}

impl Parts {
    /// `None` : pas une adresse web, ou plus qu'une origine (compte, chemin, question).
    fn of(text: &str) -> Option<Self> {
        let uri: Uri = text.parse().ok()?;
        let scheme = ["https", "http"]
            .into_iter()
            .find(|known| uri.scheme_str() == Some(known))?;
        let authority = uri.authority()?;
        let host = authority.host().to_ascii_lowercase();
        // `port_u16` ignore un port impossible : on le reconnaît à ce qui suit l'hôte.
        let port = match authority.as_str().strip_prefix(authority.host())? {
            "" => None,
            written => Some(written.strip_prefix(':')?.parse().ok()?),
        };
        let is_bare = uri.path_and_query().is_none_or(|rest| rest.as_str() == "/");
        (is_bare && !host.is_empty()).then_some(Self { scheme, host, port })
    }
}

/// Les deux fichiers de l'application, à la place que le système leur donne (XDG).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    /// Réglages du serveur installé, qui contiennent aussi ses secrets : lus ligne à ligne, jamais écrits.
    pub settings_file: PathBuf,
    pub memory_file: PathBuf,
}

impl Folders {
    /// `None` : ni dossier personnel ni dossiers XDG, rien ne peut être retenu.
    pub fn from(read: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let folder = |variable: &str, by_default: &str| {
            let chosen = read(variable)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute());
            chosen.or_else(|| read("HOME").map(|home| Path::new(&home).join(by_default)))
        };
        Some(Self {
            settings_file: folder("XDG_CONFIG_HOME", ".config")?.join("easyactions/env"),
            memory_file: folder("XDG_DATA_HOME", ".local/share")?.join("easyactions/desktop.json"),
        })
    }
}

/// L'environnement d'abord, puis le fichier de la version installée. Une adresse demandée mais fausse
/// est dite fausse : jamais remplacée en silence par une autre.
pub fn server_address(
    from_env: Option<String>,
    settings_file: Option<&Path>,
) -> Result<ServerAddress, AddressProblem> {
    let chosen = from_env.filter(|text| !text.trim().is_empty());
    let text = chosen.or_else(|| settings_file.and_then(address_in));
    ServerAddress::parse(&text.unwrap_or_default())
}

/// Lit la seule ligne `APP_ORIGIN=`. ÉCHEC FERMÉ : un fichier absent ou illisible vaut « pas d'adresse »,
/// et l'écran nomme le fichier à remplir.
fn address_in(settings_file: &Path) -> Option<String> {
    let file = fs::File::open(settings_file).ok()?;
    let lines = BufReader::new(file).lines().map_while(Result::ok);
    let value = lines.filter_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == ADDRESS_VARIABLE).then(|| value.trim().trim_matches(['"', '\'']).to_owned())
    });
    // La dernière ligne l'emporte, comme pour systemd qui lit le même fichier.
    value.last()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// Ce que le site garde dans le navigateur. Ni nom, ni login : seulement des choix.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub theme: ThemeChoice,
    pub last_org: Option<String>,
    /// Pipeline choisi, par dépôt (`organisation/dépôt`).
    pub pipelines: BTreeMap<String, u64>,
}

impl Preferences {
    /// ÉCHEC OUVERT : un fichier absent, illisible ou abîmé vaut « aucune préférence ». Au pire, un
    /// dépôt à plusieurs pipelines redemande lequel lancer.
    pub fn load(file: &Path) -> Self {
        let text = fs::read_to_string(file).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Écrit à côté puis remplace : une coupure ne laisse jamais un fichier à moitié écrit. Le dossier
    /// et le fichier ne sont lisibles que par la personne.
    pub fn save(&self, file: &Path) -> io::Result<()> {
        if let Some(folder) = file.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
        }
        let draft = file.with_extension(format!("{}.tmp", process::id()));
        let mut options = OpenOptions::new();
        let mut output = options
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&draft)?;
        output.write_all(&serde_json::to_vec_pretty(self)?)?;
        output.sync_all()?;
        fs::rename(&draft, file)
    }

    /// À la fin d'une session, comme sur le site : le thème n'est pas une donnée de la personne.
    pub fn forget_person(&mut self) {
        *self = Self {
            theme: self.theme,
            ..Self::default()
        };
    }
}
