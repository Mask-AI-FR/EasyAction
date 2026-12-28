//! Adresse du serveur, et ce que l'application retient d'une fois à l'autre.

mod support;

use std::{collections::BTreeMap, fs, os::unix::fs::PermissionsExt, path::PathBuf};

use easyactions_desktop::config::{
    AddressProblem, Folders, Preferences, ServerAddress, ThemeChoice, server_address,
};
use support::TemporaryFolder;

fn origin_of(text: &str) -> Result<String, AddressProblem> {
    ServerAddress::parse(text).map(|address| address.origin().to_owned())
}

#[test]
fn https_partout_http_seulement_sur_cet_ordinateur() {
    for (typed, origin) in [
        ("https://actions.example.com", "https://actions.example.com"),
        (
            "https://actions.example.com/",
            "https://actions.example.com",
        ),
        (
            "https://actions.example.com:8443",
            "https://actions.example.com:8443",
        ),
        (
            "  https://actions.example.com  ",
            "https://actions.example.com",
        ),
        ("http://127.0.0.1:8094", "http://127.0.0.1:8094"),
        ("http://localhost:8094", "http://localhost:8094"),
        ("http://[::1]:8094", "http://[::1]:8094"),
    ] {
        assert_eq!(origin_of(typed), Ok(origin.to_owned()), "{typed}");
    }
}

#[test]
fn l_origine_est_ecrite_comme_un_navigateur_l_ecrit() {
    // Le serveur compare l'en-tête Origin lettre pour lettre avec sa propre adresse.
    assert_eq!(
        origin_of("HTTPS://Actions.Example.COM:443"),
        Ok("https://actions.example.com".into())
    );
    assert_eq!(
        origin_of("http://LOCALHOST:80/"),
        Ok("http://localhost".into())
    );
}

#[test]
fn une_adresse_dangereuse_ou_incomplete_est_refusee_avec_sa_raison() {
    for (typed, problem) in [
        ("", AddressProblem::Missing),
        ("   ", AddressProblem::Missing),
        ("<TO_PROVIDE>", AddressProblem::Missing),
        ("http://example.com", AddressProblem::NotSecure),
        ("http://127.0.0.1.example.com", AddressProblem::NotSecure),
        ("http://192.168.1.20:8094", AddressProblem::NotSecure),
        ("ftp://127.0.0.1", AddressProblem::NotAnAddress),
        ("actions.example.com", AddressProblem::NotAnAddress),
        ("https://", AddressProblem::NotAnAddress),
        ("https://someone@example.com", AddressProblem::NotAnAddress),
        ("https://example.com/actions", AddressProblem::NotAnAddress),
        ("https://example.com?next=1", AddressProblem::NotAnAddress),
        ("https://exa mple.com", AddressProblem::NotAnAddress),
        ("https://example.com:99999", AddressProblem::NotAnAddress),
        ("https://example.com:", AddressProblem::NotAnAddress),
    ] {
        assert_eq!(origin_of(typed), Err(problem), "{typed}");
    }
}

#[test]
fn une_page_du_site_se_construit_depuis_l_origine() {
    let address = ServerAddress::parse("https://actions.example.com/").unwrap();
    assert_eq!(
        address.page("/account"),
        "https://actions.example.com/account"
    );
}

#[test]
fn les_dossiers_suivent_le_systeme() {
    let read = |known: &[(&str, &str)], name: &str| {
        known
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    };
    let home = [("HOME", "/home/someone")];
    let folders = Folders::from(|name| read(&home, name)).unwrap();
    assert_eq!(
        folders.settings_file,
        PathBuf::from("/home/someone/.config/easyactions/env")
    );
    assert_eq!(
        folders.memory_file,
        PathBuf::from("/home/someone/.local/share/easyactions/desktop.json")
    );

    let moved = [
        ("HOME", "/home/someone"),
        ("XDG_CONFIG_HOME", "/etc/me"),
        ("XDG_DATA_HOME", "relative/path"),
    ];
    let folders = Folders::from(|name| read(&moved, name)).unwrap();
    assert_eq!(
        folders.settings_file,
        PathBuf::from("/etc/me/easyactions/env")
    );
    // Un chemin relatif dépendrait du dossier de lancement : la règle du système est de l'ignorer.
    assert_eq!(
        folders.memory_file,
        PathBuf::from("/home/someone/.local/share/easyactions/desktop.json")
    );

    assert!(Folders::from(|_| None).is_none());
}

#[test]
fn l_environnement_passe_avant_le_fichier_du_serveur() {
    let folder = TemporaryFolder::new();
    let file = folder.path().join("env");
    fs::write(
        &file,
        "# APP_ORIGIN=https://commented.example.com\nPORT=8094\nNOT_APP_ORIGIN=https://other.example.com\n\
         APP_ORIGIN=\"http://127.0.0.1:8094\"\nSESSION_SECRET=<TO_PROVIDE>\n",
    )
    .unwrap();
    let origin = |from_env: Option<&str>| {
        server_address(from_env.map(str::to_owned), Some(&file))
            .map(|address| address.origin().to_owned())
    };
    assert_eq!(origin(None), Ok("http://127.0.0.1:8094".into()));
    assert_eq!(origin(Some("")), Ok("http://127.0.0.1:8094".into()));
    assert_eq!(
        origin(Some("https://chosen.example.com")),
        Ok("https://chosen.example.com".into())
    );
    // Une adresse demandée mais fausse est dite fausse : jamais remplacée en silence par une autre.
    assert_eq!(
        origin(Some("http://chosen.example.com")),
        Err(AddressProblem::NotSecure)
    );
}

#[test]
fn sans_adresse_nulle_part_l_application_le_dit() {
    let folder = TemporaryFolder::new();
    let absent = folder.path().join("env");
    assert_eq!(
        server_address(None, Some(&absent)).unwrap_err(),
        AddressProblem::Missing
    );
    assert_eq!(
        server_address(None, None).unwrap_err(),
        AddressProblem::Missing
    );
    fs::write(&absent, "PORT=8094\n").unwrap();
    assert_eq!(
        server_address(None, Some(&absent)).unwrap_err(),
        AddressProblem::Missing
    );
}

fn sample() -> Preferences {
    Preferences {
        theme: ThemeChoice::Dark,
        last_org: Some("octo-org".into()),
        pipelines: BTreeMap::from([("octo-org/api".to_owned(), 42)]),
    }
}

#[test]
fn les_preferences_survivent_a_un_redemarrage_et_restent_privees() {
    let folder = TemporaryFolder::new();
    let file = folder.path().join("new/easyactions/desktop.json");
    sample().save(&file).unwrap();
    sample().save(&file).unwrap();
    assert_eq!(Preferences::load(&file), sample());
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(file.parent().unwrap()), 0o700);
    // Rien d'autre ne reste à côté : le fichier est remplacé d'un coup, jamais à moitié écrit.
    assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn un_fichier_absent_illisible_ou_abime_vaut_aucune_preference() {
    let folder = TemporaryFolder::new();
    let file = folder.path().join("desktop.json");
    assert_eq!(Preferences::load(&file), Preferences::default());
    assert_eq!(Preferences::load(folder.path()), Preferences::default());
    for damaged in ["", "{", "[]", "{\"theme\":\"dark\",\"pipelines\":\"none\"}"] {
        fs::write(&file, damaged).unwrap();
        assert_eq!(
            Preferences::load(&file),
            Preferences::default(),
            "{damaged}"
        );
    }
    // Un fichier d'une autre version garde ce qui se lit encore.
    fs::write(&file, "{\"theme\":\"light\",\"unknown\":1}").unwrap();
    assert_eq!(Preferences::load(&file).theme, ThemeChoice::Light);
}

#[test]
fn oublier_la_personne_ne_garde_que_le_theme() {
    let mut preferences = sample();
    preferences.forget_person();
    assert_eq!(
        preferences,
        Preferences {
            theme: ThemeChoice::Dark,
            ..Preferences::default()
        }
    );
}
