use crate::app::App;
use crate::free_access::{Change, Level, State};
use crate::i18n::gettext;
use crate::model::Action;

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, id: &str, state: &State) {
    let locale = app.locale;
    let request = |change| Action::PlaylistAccess(id.into(), change);
    ui.push_id(("playlist-access", id), |ui| {
        ui.collapsing(gettext(locale, "Playlist access"), |ui| {
            if state.data.is_none()
                && !state.failed
                && state.pending.is_none()
                && app.network_reachable
            {
                app.actions.push(request(Change::Read));
            }
            if state.pending.is_some() {
                ui.spinner();
            }
            if state.failed {
                ui.label(gettext(locale, "Could not update playlist access."));
            }
            ui.add_enabled_ui(app.network_reachable && state.pending.is_none(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(access) = &state.data {
                        if access.base == Level::Blocked {
                            ui.label(gettext(locale, "Private playlist"));
                        } else {
                            ui.label(gettext(locale, "Public playlist"));
                        }
                        if let Some(level) = access.toggle() {
                            let title = if level == Level::Blocked {
                                gettext(locale, "Make private")
                            } else {
                                gettext(locale, "Make public")
                            };
                            ui.menu_button(title.as_ref(), |ui| {
                                if ui.button(title.as_ref()).clicked() {
                                    app.actions.push(request(Change::Base(level)));
                                    ui.close();
                                }
                            });
                        }
                    }
                    if ui.button(gettext(locale, "Refresh")).clicked() {
                        app.actions.push(request(Change::Read));
                    }
                });
            });
        });
    });
}
