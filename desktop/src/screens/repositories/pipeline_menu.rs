//! Le menu des pipelines d'une ligne : un choix par pipeline qu'on peut lancer.

use gpui_kit::{
    Entity, ParentElement, SharedString, Styled,
    component::{ActiveTheme, h_flex, label::Label, menu::PopupMenuItem},
};

use super::{book::RepoBook, row::RowView};
use crate::{
    run_plan::{Pipeline, RepoKey, active_pipelines},
    screens::look::SMALL_TEXT,
    server_types::WorkflowSummary,
};

/// Les pipelines d'une ligne, tels que le menu les propose.
pub fn pipeline_items(
    row: &RowView<'_>,
    repo: &RepoKey,
    book: &Entity<RepoBook>,
) -> Vec<PopupMenuItem> {
    let workflows = row.pipelines.and_then(|answer| answer.as_ref().ok());
    let chosen = match row.pipeline() {
        Some(Pipeline::Chosen(workflow)) => Some(workflow.id),
        _ => None,
    };
    let item = |workflow: &WorkflowSummary| {
        let (book, repo, id) = (book.downgrade(), repo.clone(), workflow.id);
        let path = workflow.path.as_str();
        let file = path.rsplit_once('/').map_or(path, |(_, file)| file);
        pipeline_item(&workflow.name, file)
            .checked(chosen == Some(id))
            .on_click(move |_, _, cx| {
                let _ = book.update(cx, |book, cx| book.pick_pipeline(&repo, id, cx));
            })
    };
    let active = workflows.map(|workflows| active_pipelines(workflows).map(item).collect());
    active.unwrap_or_default()
}

/// Le nom, puis le fichier : deux pipelines d'un dépôt portent souvent le même nom.
fn pipeline_item(name: &str, file: &str) -> PopupMenuItem {
    let spoken = format!("{name}, {file}");
    let (name, file) = (SharedString::from(name), SharedString::from(file));
    PopupMenuItem::element(move |_, cx| {
        let file = Label::new(file.clone())
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(SMALL_TEXT)
            .text_color(cx.theme().muted_foreground);
        h_flex()
            .w_full()
            .gap_4()
            .justify_between()
            .child(Label::new(name.clone()))
            .child(file)
    })
    .accessibility_label(spoken)
}
