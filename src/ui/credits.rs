//! The same read-only dialog opens from a song row or the player bar.
use crate::app::App;
use crate::free_credits::Credits;
use crate::i18n::gettext;
use crate::model::{Action, Loadable, Page};
use crate::theme;

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, title: &str, credits: &Loadable<Credits>) {
    let locale = app.locale;
    theme::text(
        ui,
        gettext(locale, "Credits"),
        theme::bold(20.0),
        app.palette.text,
    );
    theme::text(ui, title, theme::regular(14.0), app.palette.secondary);
    ui.separator();
    match credits {
        Loadable::Loading | Loadable::NotLoaded => {
            ui.spinner();
        }
        Loadable::Failed(_) => {
            ui.label(gettext(locale, "Could not load credits."));
        }
        Loadable::Loaded(credits) => {
            let room = (ui.clip_rect().bottom() - ui.cursor().top()).clamp(80.0, 430.0);
            egui::ScrollArea::vertical()
                .max_height(room)
                .show(ui, |ui| {
                    if credits.groups.is_empty() {
                        ui.label(gettext(locale, "No contributors listed."));
                    }
                    for (group, contributors) in &credits.groups {
                        ui.add_space(8.0);
                        if !group.is_empty() {
                            theme::section_title(ui, &app.palette, group);
                        }
                        for person in contributors {
                            if let Some(id) = &person.artist_id {
                                if ui.link(&person.name).clicked() {
                                    app.actions.push(Action::CloseDialog);
                                    app.actions.push(Action::Open(Page::Artist(id.clone())));
                                }
                            } else {
                                ui.label(&person.name);
                            }
                            if !person.role.is_empty() {
                                ui.weak(&person.role);
                            }
                        }
                    }
                    if !credits.sources.is_empty() {
                        ui.separator();
                        theme::section_title(ui, &app.palette, &gettext(locale, "Sources"));
                        ui.label(credits.sources.join(", "));
                    }
                });
        }
    }
}
