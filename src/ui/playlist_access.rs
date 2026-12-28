//! Free playlist permissions are read on demand, never inferred from profile publication.
use std::borrow::Cow;

use super::widgets;
use crate::app::App;
use crate::free_access::{Change, Level, State};
use crate::free_profiles::{Tab, valid_user};
use crate::i18n::{Locale, gettext};
use crate::model::{Action, Dialog, Page};
use crate::theme::{self, Icon};

pub(super) struct Sharing<'a> {
    pub state: &'a State,
    pub in_byline: bool,
    pub contributors: Option<String>,
}

fn privacy_label(locale: Locale, level: Level) -> Cow<'static, str> {
    if level == Level::Blocked {
        gettext(locale, "Make private")
    } else {
        gettext(locale, "Make public")
    }
}

impl Sharing<'_> {
    pub fn menu(self, app: &mut App, ui: &mut fastframe_ui::MenuUi<'_>, id: &str) {
        let palette = app.palette;
        let locale = app.locale;
        let state = self.state;
        if self.in_byline
            && state
                .data
                .as_ref()
                .is_some_and(|a| a.toggle().is_none() && !a.can_invite())
        {
            return;
        }
        widgets::menu_separator(ui, &palette);
        if !self.in_byline
            && widgets::menu_item(
                ui,
                &palette,
                Some(Icon::Users),
                &gettext(locale, "Shared with"),
            )
        {
            app.actions
                .push(Action::ShowDialog(Dialog::SharedWith(id.into())));
        }
        if state.failed {
            if widgets::menu_item(ui, &palette, Some(Icon::Refresh), &gettext(locale, "Retry")) {
                app.actions
                    .push(Action::PlaylistAccess(id.into(), Change::Read));
            }
            return;
        }
        let Some(access) = &state.data else {
            if state.pending.is_none() {
                app.actions
                    .push(Action::PlaylistAccess(id.into(), Change::Read));
            }
            widgets::menu_item_enabled(ui, &palette, None, &gettext(locale, "Loading…"), false);
            return;
        };
        let enabled = state.pending.is_none() && app.network_reachable;
        if let Some(level) = access.toggle()
            && widgets::menu_item_enabled(
                ui,
                &palette,
                None,
                &privacy_label(locale, level),
                enabled,
            )
        {
            app.actions
                .push(Action::ShowDialog(Dialog::ConfirmPlaylistAccess {
                    id: id.into(),
                    change: Change::Base(level),
                }));
        }
        if access.can_invite()
            && widgets::menu_item_enabled(
                ui,
                &palette,
                Some(Icon::Users),
                &gettext(locale, "Invite collaborators"),
                enabled,
            )
        {
            app.actions
                .push(Action::ShowDialog(Dialog::ConfirmPlaylistAccess {
                    id: id.into(),
                    change: Change::Invite,
                }));
        }
    }
}

pub(super) fn confirm(app: &mut App, ui: &mut egui::Ui, id: &str, change: Change) {
    let Some(page) = app.playlist_pages.get(id).filter(|_| app.free_web_player()) else {
        app.actions.push(Action::CloseDialog);
        return;
    };
    let locale = app.locale;
    let palette = app.palette;
    let access = page.access.data.as_ref();
    let (title, label, allowed) = match change {
        Change::Base(level) => (
            privacy_label(locale, level),
            privacy_label(locale, level),
            access.and_then(|a| a.toggle()) == Some(level),
        ),
        Change::Invite => (
            gettext(locale, "Invite collaborators"),
            gettext(locale, "Copy collaborator invite (7 days)"),
            access.is_some_and(|a| a.can_invite()),
        ),
        _ => {
            app.actions.push(Action::CloseDialog);
            return;
        }
    };
    theme::text(ui, title, theme::bold(20.0), palette.text);
    if let Some(list) = page.playlist.get() {
        theme::text(ui, &list.name, theme::semibold(15.0), palette.text);
    }
    if let Change::Base(level) = change {
        ui.add_space(8.0);
        ui.label(if level == Level::Blocked {
            gettext(locale, "Only invited people will have access. This also removes the playlist from your profile.")
        } else {
            gettext(locale, "Anyone with the link will have access.")
        });
    }
    ui.add_space(20.0);
    let enabled =
        allowed && app.network_reachable && page.access.pending.is_none() && !page.access.failed;
    super::dialogs::buttons(ui, |ui| {
        if ui
            .add_enabled_ui(enabled, |ui| theme::pill_button(ui, &palette, &label, true))
            .inner
            .clicked()
        {
            app.actions.push(Action::PlaylistAccess(id.into(), change));
            app.actions.push(Action::CloseDialog);
        }
        if theme::pill_button(ui, &palette, &gettext(locale, "Cancel"), false).clicked() {
            app.actions.push(Action::CloseDialog);
        }
    });
}

pub(super) fn shared_with(app: &mut App, ui: &mut egui::Ui, id: &str) {
    let Some(page) = app.playlist_pages.get(id).filter(|_| app.free_web_player()) else {
        app.actions.push(Action::CloseDialog);
        return;
    };
    let state = &page.access;
    let locale = app.locale;
    let palette = app.palette;
    let user = app.user_id();
    let ready = app.network_reachable && state.pending.is_none();
    let mut change = None;
    let mut profile = None;
    let mut close = false;
    ui.horizontal(|ui| {
        if let Some(access) = &state.data {
            let (icon, label) = if access.base == Level::Blocked {
                (Icon::Lock, gettext(locale, "Private playlist"))
            } else {
                (Icon::Globe, gettext(locale, "Public playlist"))
            };
            ui.add(icon.image(palette.secondary, 16.0));
            theme::subtle(ui, &palette, &label);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = theme::icon_button(
                ui,
                Icon::X,
                18.0,
                palette.secondary,
                palette.text,
                &gettext(locale, "Close"),
            )
            .clicked();
            if state.pending.is_some() {
                ui.spinner();
            } else if ready
                && (state.data.is_none() && !state.failed
                    || theme::icon_button(
                        ui,
                        Icon::Refresh,
                        16.0,
                        palette.secondary,
                        palette.text,
                        &gettext(locale, "Refresh"),
                    )
                    .clicked())
            {
                change = Some(Change::Read);
            }
        });
    });
    theme::text(
        ui,
        gettext(locale, "Shared with"),
        theme::bold(22.0),
        palette.text,
    );
    ui.add_space(8.0);
    ui.separator();
    if state.failed {
        ui.label(gettext(locale, "Could not update playlist access."));
    }
    let room = (ui.clip_rect().bottom() - ui.cursor().top()).clamp(80.0, 430.0);
    egui::ScrollArea::vertical()
        .id_salt(("shared-with", id))
        .max_height(room)
        .show(ui, |ui| {
            let mut row = |username: &str,
                           name: &str,
                           owner: bool,
                           contributor: bool,
                           edit: bool,
                           next| {
                let role = if owner {
                    gettext(locale, "Creator")
                } else if contributor {
                    gettext(locale, "Collaborator")
                } else {
                    gettext(locale, "Listener")
                };
                ui.push_id(username, |ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 36.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if edit {
                                if let Some(action) = role_menu(app, ui, &role, username, next) {
                                    change = Some(action);
                                }
                            } else {
                                theme::subtle(ui, &palette, &role);
                            }
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    if valid_user(username) {
                                        if theme::link(
                                            ui,
                                            name,
                                            theme::semibold(14.0),
                                            palette.text,
                                        )
                                        .clicked()
                                        {
                                            profile =
                                                Some(Page::Profile(username.into(), Tab::Overview));
                                        }
                                    } else {
                                        theme::text(ui, name, theme::semibold(14.0), palette.text);
                                    }
                                },
                            );
                        },
                    );
                });
            };
            if let Some(access) = &state.data {
                for m in &access.members {
                    let edit = ready
                        && !state.failed
                        && access.admin
                        && !m.owner
                        && user.is_some_and(|u| u != m.username);
                    row(
                        &m.username,
                        &m.name,
                        m.owner,
                        m.level == Level::Contributor,
                        edit,
                        access.next_role(m),
                    );
                }
            } else if let Some(list) = page.playlist.get() {
                // Header profiles remain usable even when permissions are unavailable.
                for m in &list.web_members {
                    row(&m.username, &m.name, m.owner, m.contributor, false, None);
                }
            }
        });
    if close || profile.is_some() {
        app.actions.push(Action::CloseDialog);
        if let Some(page) = profile {
            app.actions.push(Action::Open(page));
        }
    } else if let Some(change) = change {
        app.actions.push(Action::PlaylistAccess(id.into(), change));
    }
}

fn role_menu(
    app: &App,
    ui: &mut egui::Ui,
    role: &str,
    username: &str,
    next: Option<Level>,
) -> Option<Change> {
    let button = theme::soft_button(ui, &app.palette, Some(Icon::ChevronDown), role, false);
    fastframe_ui::Menu::new()
        .show(&button, |ui| {
            if let Some(level) = next {
                let title = if level == Level::Viewer {
                    gettext(app.locale, "Make listener")
                } else {
                    gettext(app.locale, "Make collaborator")
                };
                if widgets::menu_item(ui, &app.palette, None, &title) {
                    return Some(Change::Role(username.into(), level));
                }
            }
            widgets::menu_item(
                ui,
                &app.palette,
                None,
                &gettext(app.locale, "Remove from playlist"),
            )
            .then(|| Change::Remove(username.into()))
        })
        .flatten()
}
