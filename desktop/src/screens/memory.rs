//! Ce que l'application retient de la personne, et quand elle l'oublie.

use std::{fs, path::PathBuf};

use gpui_kit::Context;

use crate::config::Preferences;

/// Comme sur le site, les choix d'une personne ne survivent pas à sa session : ils quittent le fichier
/// dès qu'elle finit. Mis de côté en mémoire, ils reviennent si c'est la même personne qui se reconnecte.
pub struct Memory {
    file: Option<PathBuf>,
    preferences: Preferences,
    /// La personne de la session ouverte, ou de la dernière. Jamais écrite.
    login: Option<String>,
    set_aside: Option<Preferences>,
}

impl Memory {
    pub fn open(file: Option<PathBuf>) -> Self {
        let preferences = file.as_deref().map(Preferences::load).unwrap_or_default();
        Self {
            file,
            preferences,
            login: None,
            set_aside: None,
        }
    }

    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }

    pub fn change(&mut self, change: impl FnOnce(&mut Preferences), cx: &mut Context<Self>) {
        change(&mut self.preferences);
        // ÉCHEC OUVERT : un disque plein ou protégé n'empêche pas de travailler. Au pire, un dépôt à
        // plusieurs pipelines redemandera lequel lancer.
        let _ = self.save();
        cx.notify();
    }

    /// Une session s'ouvre. `true` : c'est la personne d'avant, et ce qu'elle faisait est encore là.
    pub fn welcome(&mut self, login: &str, cx: &mut Context<Self>) -> bool {
        let is_back = self
            .login
            .as_deref()
            .is_some_and(|known| known.eq_ignore_ascii_case(login));
        self.login = Some(login.to_owned());
        if let Some(kept) = self.set_aside.take().filter(|_| is_back) {
            let theme = self.preferences.theme;
            self.change(|current| *current = Preferences { theme, ..kept }, cx);
        }
        is_back
    }

    /// Le serveur a fermé la session, ou il n'y en avait pas.
    pub fn end_session(&mut self, cx: &mut Context<Self>) {
        if self.login.is_some() && self.set_aside.is_none() {
            self.set_aside = Some(self.preferences.clone());
        }
        self.erase(cx);
    }

    /// La personne s'est déconnectée : plus rien d'elle, même en mémoire.
    pub fn forget(&mut self, cx: &mut Context<Self>) {
        self.login = None;
        self.set_aside = None;
        self.erase(cx);
    }

    fn erase(&mut self, cx: &mut Context<Self>) {
        self.preferences.forget_person();
        if let (Err(_), Some(file)) = (self.save(), &self.file) {
            // ÉCHEC FERMÉ : ne pas pouvoir réécrire ne doit pas laisser les choix de la personne dans le
            // fichier. On l'efface, quitte à perdre aussi le thème.
            let _ = fs::remove_file(file);
        }
        cx.notify();
    }

    fn save(&self) -> std::io::Result<()> {
        match &self.file {
            Some(file) => self.preferences.save(file),
            None => Ok(()),
        }
    }
}
