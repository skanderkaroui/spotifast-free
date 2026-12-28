//! Free account operations. The backend only runs these with the web player
//! that owns the request. No account data is copied into local settings.
use crate::{app::App, backend::ApiRequest, i18n::gettext};
use std::collections::HashMap;

pub const EPISODES: &str = "spotify:collection:your-episodes";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Pins,
    PinPermission { uri: String, name: String },
    Privacy(Option<crate::free_privacy::Change>),
    Control(crate::free_controls::Key, Option<bool>),
    Pin(String, bool),
    Folder(crate::free_folders::Edit),
}

#[derive(Debug)]
pub enum Reply {
    Pins(Pins),
    Privacy(crate::free_privacy::Values),
    Control(crate::free_controls::Status),
    Changed,
    PinLimit,
}

#[derive(Default, Debug)]
pub struct Pins {
    pub keys: Vec<String>,
    pub pinnable: HashMap<String, Permission>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Checking,
    Allowed,
    Denied,
    Failed,
}

impl Pins {
    pub fn allows(&self, uri: &str) -> bool {
        self.pinnable.get(uri) == Some(&Permission::Allowed)
    }

    fn check(&mut self, uri: &str) -> bool {
        if !matches!(self.pinnable.get(uri), None | Some(Permission::Failed)) {
            return false;
        }
        self.pinnable.insert(uri.into(), Permission::Checking);
        true
    }
}

#[derive(Default)]
pub struct State {
    #[cfg(feature = "demo")]
    pub demo_create_menu: bool,
    pub pins: Pins,
    pub privacy: crate::free_privacy::State,
    pub controls: crate::free_controls::Controls,
    pub previous_tree: Option<Vec<crate::player::RootlistEntry>>,
    pub requested: bool,
    pub pins_failed: bool,
    pub pin_pending: Option<Vec<String>>,
}

impl App {
    pub fn library_pins(&self) -> Vec<String> {
        if self.free_web_player() {
            self.web_account.pins.keys.clone()
        } else {
            self.settings.library_pins()
        }
    }

    pub fn account_request(&mut self, request: Request) {
        if !self.free_web_player() {
            return;
        }
        let Some(account) = self.user_id().map(str::to_owned) else {
            return;
        };
        let state = &mut self.web_account;
        let started = match &request {
            Request::Privacy(change) => state.privacy.begin(*change),
            Request::Control(key, target) => state.controls.begin(key, *target),
            Request::PinPermission { uri, .. } => state.pins.check(uri),
            Request::Pin(key, pinned) => state.begin_pin(key, *pinned),
            Request::Folder(edit) => {
                if state.previous_tree.is_some() {
                    return;
                }
                let Some(next) = edit.preview(&self.rootlist) else {
                    return;
                };
                state.previous_tree = Some(std::mem::replace(&mut self.rootlist, next));
                true
            }
            Request::Pins => {
                if state.pin_pending.is_some() || (state.requested && !state.pins_failed) {
                    return;
                }
                state.requested = true;
                state.pins_failed = false;
                true
            }
        };
        if started {
            self.backend.api(ApiRequest::FreeAccount(account, request));
        }
    }

    pub fn account_reply(
        &mut self,
        account: String,
        request: Request,
        result: Result<Reply, crate::api::ApiError>,
    ) {
        if !self.free_web_player() || self.user_id() != Some(&account) {
            return;
        }
        let state = &mut self.web_account;
        match request {
            Request::Privacy(change) => {
                let value = if let Ok(Reply::Privacy(v)) = result {
                    Some(v)
                } else {
                    None
                };
                state.privacy.finish(value);
                if value.is_none() && change.is_some() {
                    self.toast_error(gettext(self.locale, "Spotify couldn't save this change."));
                }
            }
            Request::Control(key, target) => {
                let value = if let Ok(Reply::Control(status)) = result {
                    Some(status)
                } else {
                    None
                };
                if state.controls.finish(key, target, value) {
                    self.toast_error(gettext(self.locale, "Spotify couldn't save this change."));
                }
            }
            Request::Folder(_) => {
                if let Some(previous) = state.previous_tree.take()
                    && result.is_err()
                {
                    self.rootlist = previous;
                    self.toast_error(gettext(self.locale, "Spotify couldn't save this change."));
                }
                self.read_rootlist();
            }
            Request::Pins => {
                if let Ok(Reply::Pins(pins)) = result {
                    state.pins = pins;
                } else {
                    state.pins_failed = true;
                }
            }
            Request::PinPermission { uri, .. } => {
                if state.pins.pinnable.get(&uri) == Some(&Permission::Checking) {
                    let permission = match result {
                        Ok(Reply::Pins(page)) => page
                            .pinnable
                            .get(&uri)
                            .copied()
                            .unwrap_or(Permission::Denied),
                        _ => Permission::Failed,
                    };
                    state.pins.pinnable.insert(uri, permission);
                }
            }
            Request::Pin(..) => {
                let Some(previous) = state.pin_pending.take() else {
                    return;
                };
                if let Ok(Reply::Pins(pins)) = result {
                    state.pins.keys = pins.keys;
                    state.pins.pinnable.extend(pins.pinnable);
                } else {
                    state.pins.keys = previous;
                    let message = if matches!(result, Ok(Reply::PinLimit)) {
                        gettext(self.locale, "Unpin another item first.")
                    } else {
                        gettext(self.locale, "Spotify couldn't save this change.")
                    };
                    self.toast_error(message);
                }
            }
        }
    }
}

impl State {
    fn begin_pin(&mut self, key: &str, pinned: bool) -> bool {
        if self.pin_pending.is_some()
            || self.pins.keys.iter().any(|v| v == key) == pinned
            || (pinned && !self.pins.allows(key))
        {
            return false;
        }
        self.pin_pending = Some(self.pins.keys.clone());
        if pinned {
            self.pins.keys.insert(0, key.into());
        } else {
            self.pins.keys.retain(|v| v != key);
        }
        true
    }
}

#[cfg(free_helper)]
mod wire {
    use super::*;
    use crate::settings::LIKED_SONGS_KEY;
    use crate::{
        api::ApiError,
        free_reads::{answer, persisted},
    };
    use serde_json::{Value, json};

    fn library(text: &str) -> Value {
        persisted(
            "libraryV3",
            "83c39c86ce0bd2f045ba068154ef1bf7a75483951fa1c7f1bf28a77b9540f38c",
            json!({
                "filters": [], "order": null, "textFilter": text,
                "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "PRERELEASES_V2", "CLIPS", "EVENTS"],
                "limit": 50, "offset": 0, "flatten": !text.is_empty(), "expandedFolders": [],
                "folderUri": null, "includeFoldersWhenFlattening": true,
            }),
        )
    }

    fn query(request: &Request, account: &str) -> Value {
        match request {
            Request::Privacy(_) | Request::Control(..) | Request::Folder(_) => {
                unreachable!("handled separately")
            }
            Request::Pins => library(""),
            Request::PinPermission { name, .. } => library(name),
            Request::Pin(key, pin) => {
                let uri = if key == LIKED_SONGS_KEY {
                    crate::link::liked_songs_uri(account)
                } else {
                    key.clone()
                };
                persisted(
                    if *pin {
                        "pinLibraryItem"
                    } else {
                        "unpinLibraryItem"
                    },
                    "896ebcb47815681340860d121cb5d494e157e2a78d3950385cd54e0393c67148",
                    json!({"pinnableItemUri":uri}),
                )
            }
        }
    }

    fn parse(request: &Request, v: &Value) -> Result<Reply, ApiError> {
        let failed = || ApiError::Decode("Unexpected library answer".into());
        if v["errors"].as_array().is_some_and(|e| !e.is_empty()) {
            return Err(failed());
        }
        match request {
            Request::Privacy(_) | Request::Control(..) | Request::Folder(_) => Err(failed()),
            Request::Pins | Request::PinPermission { .. } => {
                let mut pins = Pins::default();
                let rows = v
                    .pointer("/data/me/libraryV3/items")
                    .and_then(Value::as_array)
                    .ok_or_else(failed)?;
                for row in rows {
                    let Some(uri) = row.pointer("/item/data/uri").and_then(Value::as_str) else {
                        continue;
                    };
                    let key = if uri == "spotify:collection:tracks" {
                        LIKED_SONGS_KEY
                    } else {
                        uri
                    };
                    if row["pinned"] == true {
                        pins.keys.push(key.to_owned());
                    }
                    pins.pinnable.insert(
                        key.to_owned(),
                        if row["pinnable"] == true {
                            Permission::Allowed
                        } else {
                            Permission::Denied
                        },
                    );
                }
                Ok(Reply::Pins(pins))
            }
            Request::Pin(_, true) => match v
                .pointer("/data/pinItemInLibrary/pinResult")
                .and_then(Value::as_str)
            {
                Some("SUCCESSFUL") => Ok(Reply::Changed),
                Some("FAILED_ITEM_LIMIT_REACHED") => Ok(Reply::PinLimit),
                _ => Err(failed()),
            },
            Request::Pin(_, false) => v["data"]
                .as_object()
                .filter(|d| d.values().any(|v| !v.is_null() && v != false))
                .map(|_| Reply::Changed)
                .ok_or_else(failed),
        }
    }

    pub async fn handle(
        reader: &crate::web_player::Reader,
        account: &str,
        request: &Request,
    ) -> Result<Reply, ApiError> {
        if let Request::Privacy(change) = request {
            return crate::free_privacy::handle(reader, account, *change)
                .await
                .map(Reply::Privacy);
        }
        if let Request::Control(key, target) = request {
            return crate::free_controls::handle(reader, account, key, *target)
                .await
                .map(Reply::Control);
        }
        if let Request::Folder(edit) = request {
            return crate::free_folders::apply(reader, account, edit)
                .await
                .map(|()| Reply::Changed);
        }
        let body = answer(reader.query(&query(request, account)).await)?;
        let result = parse(request, &body)?;
        let Request::Pin(key, target) = request else {
            return Ok(result);
        };
        if matches!(result, Reply::PinLimit) {
            return Ok(result);
        }
        // The unpin mutation has no documented success enum. Confirm the
        // actual pin block, including its order, not just a nonempty reply.
        for attempt in 0..3 {
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            }
            let body = answer(reader.query(&query(&Request::Pins, account)).await)?;
            if let Some(pins) = confirmed(&body, key, *target)? {
                return Ok(Reply::Pins(pins));
            }
        }
        Err(ApiError::Decode("Pin change was not confirmed".into()))
    }

    fn confirmed(v: &Value, key: &str, target: bool) -> Result<Option<Pins>, ApiError> {
        let Reply::Pins(pins) = parse(&Request::Pins, v)? else {
            unreachable!()
        };
        Ok((pins.keys.iter().any(|k| k == key) == target).then_some(pins))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn pin_permissions_use_the_item_name_but_match_the_exact_uri() {
            let request = Request::PinPermission {
                name: "Playlist 2".into(),
                uri: "spotify:playlist:playlist00000000000002".into(),
            };
            let mut initial = query(&Request::Pins, "person");
            assert_eq!(initial["operationName"], "libraryV3");
            assert_eq!(initial["variables"]["flatten"], false);
            assert_eq!(initial["variables"]["textFilter"], "");
            initial["variables"]["flatten"] = json!(true);
            initial["variables"]["textFilter"] = json!("Playlist 2");
            assert_eq!(query(&request, "person"), initial);
            let mut body: Value =
                serde_json::from_str(include_str!("testdata/free/account-library.json")).unwrap();
            let rows = &mut body["data"]["me"]["libraryV3"]["items"];
            rows[1]["item"]["data"]["name"] = json!("Playlist 2");
            rows[1]["pinnable"] = json!(false);
            let Reply::Pins(pins) = parse(&request, &body).unwrap() else {
                panic!()
            };
            assert!(pins.allows("spotify:playlist:playlist00000000000002"));
            assert!(!pins.allows("spotify:playlist:playlist00000000000001"));
            assert!(parse(&request, &json!({"errors":[{}]})).is_err());
        }

        #[test]
        fn library_pins_are_account_scoped_and_only_pinnable_rows_can_change() {
            let v =
                serde_json::from_str(include_str!("testdata/free/account-library.json")).unwrap();
            let Reply::Pins(pins) = parse(&Request::Pins, &v).unwrap() else {
                panic!()
            };
            assert_eq!(
                pins.keys,
                [LIKED_SONGS_KEY, "spotify:playlist:playlist00000000000001"]
            );
            assert!(confirmed(&v, LIKED_SONGS_KEY, false).unwrap().is_none());
            assert!(confirmed(&v, LIKED_SONGS_KEY, true).unwrap().is_some());
            assert!(confirmed(&json!({}), LIKED_SONGS_KEY, false).is_err());
            let mut state = State {
                pins,
                ..Default::default()
            };
            assert!(!state.begin_pin("other", true));
            assert!(state.begin_pin(LIKED_SONGS_KEY, false));
            assert_eq!(state.pins.keys.len(), 1);
            assert!(!state.begin_pin(LIKED_SONGS_KEY, true));
            assert!(parse(&Request::Pins, &json!({})).is_err());
            assert!(
                matches!(parse(&Request::Pins,&json!({"data":{"me":{"libraryV3":{"items":[]}}}})),Ok(Reply::Pins(p)) if p.keys.is_empty())
            );
        }
        #[test]
        fn pins_send_one_uri_and_respect_spotifys_result() {
            let pin = Request::Pin("spotify:album:one".into(), true);
            let q = query(&pin, "person");
            assert_eq!(q["operationName"], "pinLibraryItem");
            assert_eq!(
                q["variables"],
                json!({"pinnableItemUri":"spotify:album:one"})
            );
            let q = query(&Request::Pin(LIKED_SONGS_KEY.into(), false), "person");
            assert_eq!(q["operationName"], "unpinLibraryItem");
            assert_eq!(
                q["variables"]["pinnableItemUri"],
                "spotify:user:person:collection"
            );
            assert!(matches!(
                parse(
                    &pin,
                    &json!({"data":{"pinItemInLibrary":{"pinResult":"FAILED_ITEM_LIMIT_REACHED"}}})
                ),
                Ok(Reply::PinLimit)
            ));
            assert!(
                parse(
                    &pin,
                    &json!({"data":{"pinItemInLibrary":{"pinResult":"FAILED_ITEM_IN_FOLDER"}}})
                )
                .is_err()
            );
        }
    }
}
#[cfg(free_helper)]
pub use wire::handle;
