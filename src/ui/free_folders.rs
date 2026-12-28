//! Folder actions on Free use the existing playlist tree, in both views.
use crate::{
    app::App,
    free_account::Request,
    free_folders::{Edit, new_id},
    i18n::gettext,
    model::{Action, Dialog},
    player::RootlistEntry as Row,
    theme,
};

pub(super) fn menu(
    app: &mut App,
    ui: &mut fastframe_ui::MenuUi<'_>,
    key: &str,
    name: &str,
    folder: bool,
) {
    if !app.free_web_player() || app.web_account.previous_tree.is_some() {
        return;
    }
    let locale = app.locale;
    let edit = if folder
        && super::widgets::menu_item(ui, &app.palette, None, &gettext(locale, "Edit details"))
    {
        Edit::Rename {
            id: key.into(),
            name: name.into(),
        }
    } else if super::widgets::menu_item(ui, &app.palette, None, &gettext(locale, "Move to folder"))
    {
        Edit::Move {
            source: key.into(),
            parent: None,
        }
    } else if folder
        && super::widgets::menu_item(ui, &app.palette, None, &gettext(locale, "Delete"))
    {
        Edit::Dissolve(key.into())
    } else {
        return;
    };
    app.actions
        .push(Action::ShowDialog(Dialog::Folder(edit, name.into())));
}

pub(super) fn create(app: &mut App, ui: &mut egui::Ui) {
    if app.free_web_player()
        && app.web_account.previous_tree.is_none()
        && theme::soft_button(
            ui,
            &app.palette,
            None,
            &gettext(app.locale, "Create folder"),
            false,
        )
        .clicked()
    {
        app.actions.push(Action::ShowDialog(Dialog::Folder(
            Edit::Create {
                id: new_id(),
                name: String::new(),
            },
            String::new(),
        )));
    }
}

pub(super) fn dialog(app: &mut App, ui: &mut egui::Ui, mut edit: Edit, title: &str) {
    let locale = app.locale;
    let button = match &mut edit {
        Edit::Create { name, .. } | Edit::Rename { name, .. } => {
            theme::section_title(ui, &app.palette, &gettext(locale, "Folder"));
            ui.add(egui::TextEdit::singleline(name).hint_text(gettext(locale, "Name")));
            gettext(locale, "Save")
        }
        Edit::Dissolve(_) => {
            theme::section_title(
                ui,
                &app.palette,
                &gettext(locale, "Delete “{name}”").replace("{name}", title),
            );
            ui.label(gettext(
                locale,
                "All playlists and subfolders will be kept.",
            ));
            gettext(locale, "Delete")
        }
        Edit::Move { source, parent } => {
            theme::section_title(ui, &app.palette, title);
            ui.label(gettext(locale, "Move to folder"));
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| {
                    ui.selectable_value(parent, None, gettext(locale, "Library"));
                    let mut path = Vec::new();
                    for row in &app.rootlist {
                        match row {
                            Row::FolderStart { id, name } => {
                                path.push(name.as_str());
                                if id != source {
                                    ui.selectable_value(parent, Some(id.clone()), path.join(" / "));
                                }
                            }
                            Row::FolderEnd => {
                                path.pop();
                            }
                            Row::Playlist(_) => {}
                        }
                    }
                });
            gettext(locale, "Move to folder")
        }
    };
    if let Some(Dialog::Folder(draft, _)) = &mut app.dialog {
        *draft = edit.clone();
    }
    if let Edit::Create { name, .. } | Edit::Rename { name, .. } = &mut edit {
        *name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                edit.preview(&app.rootlist).is_some(),
                egui::Button::new(button),
            )
            .clicked()
        {
            app.actions.push(Action::FreeAccount(Request::Folder(edit)));
            app.actions.push(Action::CloseDialog);
        }
        if ui.button(gettext(locale, "Cancel")).clicked() {
            app.actions.push(Action::CloseDialog);
        }
    });
}
