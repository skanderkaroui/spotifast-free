use crate::app::App;
use crate::free_access::{Change, Level, State};
use crate::i18n::gettext;
use crate::model::Action;

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, id: &str, state: &State) {
    let locale = app.locale;
    let request = |change| Action::PlaylistAccess(id.into(), change);
    ui.push_id(("playlist-access", id), |ui| {
        egui::CollapsingHeader::new(gettext(locale, "Playlist access"))
            .default_open(state.data.is_some())
            .show(ui, |ui| {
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
                            if access.can_invite()
                                && ui
                                    .button(gettext(locale, "Copy collaborator invite (7 days)"))
                                    .clicked()
                            {
                                app.actions.push(request(Change::Invite));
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
                    if let Some(access) = &state.data {
                        for member in &access.members {
                            let role = if member.owner {
                                gettext(locale, "Creator")
                            } else if member.level == Level::Contributor {
                                gettext(locale, "Collaborator")
                            } else {
                                gettext(locale, "Listener")
                            };
                            ui.push_id(&member.username, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(&member.name);
                                    if !access.admin
                                        || member.owner
                                        || app.user_id() == Some(member.username.as_str())
                                    {
                                        ui.weak(role);
                                        return;
                                    }
                                    ui.menu_button(role.as_ref(), |ui| {
                                        if let Some(level) = access.next_role(member) {
                                            let title = if level == Level::Viewer {
                                                gettext(locale, "Make listener")
                                            } else {
                                                gettext(locale, "Make collaborator")
                                            };
                                            if ui.button(title).clicked() {
                                                app.actions.push(request(Change::Role(
                                                    member.username.clone(),
                                                    level,
                                                )));
                                                ui.close();
                                            }
                                        }
                                        if ui
                                            .button(gettext(locale, "Remove from playlist"))
                                            .clicked()
                                        {
                                            app.actions.push(request(Change::Remove(
                                                member.username.clone(),
                                            )));
                                            ui.close();
                                        }
                                    });
                                })
                            });
                        }
                    }
                });
            });
    });
}
