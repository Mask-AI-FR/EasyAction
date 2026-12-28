//! Chercher, filtrer et trier les dépôts. Mêmes règles que le site (`domain/repoQuery.ts`), rejouées sur
//! ses exemples ; sans pages, car la liste défile.

use std::cmp::Ordering;

use crate::server_types::{RepoSummary, RepoVisibility};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RepoSort {
    /// Les derniers modifiés d'abord.
    #[default]
    Pushed,
    Name,
}

/// `None` : tous.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoQuery {
    pub search: String,
    pub visibility: Option<RepoVisibility>,
    pub language: Option<String>,
    pub shows_archived: bool,
    pub sort: RepoSort,
}

impl RepoQuery {
    /// Combien de filtres sont mis ; la recherche se voit d'elle-même.
    pub fn filters_count(&self) -> usize {
        let is_set = [
            self.visibility.is_some(),
            self.language.is_some(),
            self.shows_archived,
        ];
        is_set.into_iter().filter(|is_set| *is_set).count()
    }

    /// Fait-il partie de ceux qu'on dénombre ? Un dépôt archivé ne lance plus rien.
    pub fn counts(&self, repo: &RepoSummary) -> bool {
        self.shows_archived || !repo.archived
    }

    fn matches(&self, repo: &RepoSummary, needle: &str) -> bool {
        let has_needle = |text: &str| text.to_lowercase().contains(needle);
        self.counts(repo)
            && self
                .visibility
                .is_none_or(|wanted| wanted == repo.visibility)
            && (self.language.is_none() || self.language == repo.language)
            && (has_needle(&repo.name) || repo.description.as_deref().is_some_and(has_needle))
    }
}

/// La place, dans `repos`, de chaque dépôt qui correspond, dans l'ordre à montrer.
pub fn query_repos(repos: &[RepoSummary], query: &RepoQuery) -> Vec<usize> {
    let needle = query.search.trim().to_lowercase();
    let mut found: Vec<_> = (0..repos.len())
        .filter(|&place| query.matches(&repos[place], &needle))
        .collect();
    found.sort_by(|&a, &b| compare(&repos[a], &repos[b], query.sort));
    found
}

/// Les langages présents, triés, pour le filtre.
pub fn languages_of(repos: &[RepoSummary]) -> Vec<String> {
    let mut languages: Vec<_> = repos
        .iter()
        .filter_map(|repo| repo.language.clone())
        .collect();
    languages.sort_by(|a, b| compare_names(a, b));
    languages.dedup();
    languages
}

fn compare(a: &RepoSummary, b: &RepoSummary, sort: RepoSort) -> Ordering {
    let by_name = compare_names(&a.name, &b.name);
    match sort {
        RepoSort::Name => by_name,
        // Les dates de GitHub se comparent comme des textes ; un dépôt vide n'en a pas et va à la fin.
        RepoSort::Pushed => b.pushed_at.cmp(&a.pushed_at).then(by_name),
    }
}

/// L'ordre des navigateurs en anglais, sans la casse : cette ponctuation, puis les chiffres, puis les
/// lettres. Celui des octets mettrait `alpha.2` avant `alpha_2`, et le site l'inverse.
fn compare_names(a: &str, b: &str) -> Ordering {
    ranks(a).cmp(ranks(b))
}

/// À rang égal, l'ordre des caractères met les chiffres avant les lettres.
const PUNCTUATION: &str = " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";

fn ranks(name: &str) -> impl Iterator<Item = (usize, char)> {
    name.chars().flat_map(char::to_lowercase).map(|letter| {
        (
            PUNCTUATION.find(letter).unwrap_or(PUNCTUATION.len()),
            letter,
        )
    })
}
