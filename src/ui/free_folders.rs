//! Free folder actions use the sidebar's playlist tree in both list and grid.
use super::{dialogs, widgets};
use crate::{
    app::App,
    free_account::Request,
    free_folders::{Edit, new_id},
    i18n::gettext,
    model::{Action, Dialog},
    theme::{self, Icon},
};

pub(super) fn menu(
    app: &mut App,
    ui: &mut fastframe_ui::MenuUi<'_>,
    key: &str,
    name: &str,
    folder: bool,
) {
    if app.web_account.previous_tree.is_some() {
        return;
    }
    let locale = app.locale;
    let palette = app.palette;
    if folder
        && widgets::menu_item(
            ui,
            &palette,
            Some(Icon::Pencil),
            &gettext(locale, "Edit details"),
        )
    {
        app.actions.push(Action::ShowDialog(Dialog::Folder {
            id: Some(key.into()),
            name: name.into(),
        }));
    }
    let destinations =
        crate::free_folders::destinations(&app.rootlist, key, &gettext(locale, "Library"));
    if !destinations.is_empty() {
        widgets::menu_submenu(
            ui,
            &palette,
            Some(Icon::Library),
            &gettext(locale, "Move to folder"),
            |ui| {
                for (parent, label) in destinations {
                    if widgets::menu_item(ui, &palette, None, &label) {
                        app.actions
                            .push(Action::FreeAccount(Request::Folder(Edit::Move {
                                source: key.into(),
                                parent,
                            })));
                    }
                }
            },
        );
    }
    if folder && widgets::menu_item(ui, &palette, Some(Icon::Trash), &gettext(locale, "Delete")) {
        app.actions
            .push(Action::ShowDialog(Dialog::ConfirmDeleteFolder {
                id: key.into(),
                name: name.into(),
            }));
    }
}

pub(super) fn dialog(app: &mut App, ui: &mut egui::Ui) {
    let locale = app.locale;
    let palette = app.palette;
    let mut confirm = |ui: &mut egui::Ui, button: &str, valid: bool, submit: bool| {
        ui.add_space(20.0);
        let mut confirmed = false;
        dialogs::buttons(ui, |ui| {
            let save = ui
                .add_enabled_ui(valid, |ui| theme::pill_button(ui, &palette, button, true))
                .inner;
            confirmed = valid && (save.clicked() || submit);
            if theme::pill_button(ui, &palette, &gettext(locale, "Cancel"), false).clicked() {
                app.actions.push(Action::CloseDialog);
            }
        });
        confirmed
    };
    let edit = match &mut app.dialog {
        Some(Dialog::Folder { id, name }) => {
            let (title, button) = if id.is_some() {
                (gettext(locale, "Edit details"), gettext(locale, "Save"))
            } else {
                (gettext(locale, "Create folder"), gettext(locale, "Create"))
            };
            theme::text(ui, title, theme::bold(20.0), palette.text);
            ui.add_space(12.0);
            let label = theme::text(
                ui,
                gettext(locale, "Name"),
                theme::medium(13.0),
                palette.secondary,
            );
            let field = dialogs::text_field(
                ui,
                &palette,
                locale,
                "folder-name",
                name,
                &gettext(locale, "Folder"),
                true,
            )
            .labelled_by(label.id);
            let submit =
                field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            let changed = id.as_ref().is_none_or(|id| app.rootlist.iter().any(|row| {
                matches!(row, crate::player::RootlistEntry::FolderStart { id: current, name: old } if current == id && old != &name)
            }));
            if !confirm(ui, &button, changed && !name.is_empty(), submit) {
                return;
            }
            match id {
                Some(id) => Edit::Rename {
                    id: id.clone(),
                    name,
                },
                None => Edit::Create { id: new_id(), name },
            }
        }
        Some(Dialog::ConfirmDeleteFolder { id, name }) => {
            theme::text(
                ui,
                gettext(locale, "Delete “{name}”").replace("{name}", name),
                theme::bold(20.0),
                palette.text,
            );
            ui.add_space(12.0);
            ui.label(gettext(
                locale,
                "All playlists and subfolders will be kept.",
            ));
            if !confirm(ui, &gettext(locale, "Delete"), true, false) {
                return;
            }
            Edit::Dissolve(id.clone())
        }
        _ => return,
    };
    app.actions.push(Action::FreeAccount(Request::Folder(edit)));
    app.actions.push(Action::CloseDialog);
}
