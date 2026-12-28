//! Free playlist sharing. The rootlist's public flag is profile publication,
//! not the permission somebody following a link will get.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Level {
    Blocked,
    Viewer,
    Contributor,
}

#[derive(Clone, Debug)]
pub struct Access {
    pub base: Level,
    pub admin: bool,
    pub grantable: Vec<Level>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Read,
    Base(Level),
}

impl Access {
    pub fn toggle(&self) -> Option<Level> {
        let level = match self.base {
            Level::Blocked => Level::Viewer,
            Level::Viewer => Level::Blocked,
            Level::Contributor => return None,
        };
        (self.admin && self.grantable.contains(&level)).then_some(level)
    }

    pub fn apply(&mut self, change: &Change) -> bool {
        match change {
            Change::Read => true,
            Change::Base(level) if self.toggle() == Some(*level) => {
                self.base = *level;
                true
            }
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct State {
    pub data: Option<Access>,
    pub pending: Option<(u64, Option<Access>)>,
    pub failed: bool,
}

#[cfg(free_helper)]
pub mod web {
    use super::*;
    use crate::api::ApiError;
    use crate::free_reads::{answer, persisted};
    use crate::web_player::Reader;
    use serde_json::{Value, json};

    impl Level {
        fn from_value(value: &Value) -> Option<Self> {
            match value.as_str()? {
                "VIEWER" => Some(Self::Viewer),
                "BLOCKED" => Some(Self::Blocked),
                "CONTRIBUTOR" => Some(Self::Contributor),
                _ => None,
            }
        }
        fn name(self) -> &'static str {
            match self {
                Self::Viewer => "VIEWER",
                Self::Blocked => "BLOCKED",
                Self::Contributor => "CONTRIBUTOR",
            }
        }
    }

    fn invalid() -> ApiError {
        ApiError::Decode("Playlist permissions unavailable or changed".into())
    }

    fn parse(body: &Value) -> Result<Access, ApiError> {
        let list = &body["data"]["playlistV2"];
        let caps = &list["currentUserCapabilities"];
        if list["__typename"] != "Playlist" || caps["canView"] != true {
            return Err(invalid());
        }
        Ok(Access {
            base: Level::from_value(&list["basePermission"]).ok_or_else(invalid)?,
            admin: caps["canAdministratePermissions"] == true,
            grantable: caps["grantableLevel"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Level::from_value)
                .collect(),
        })
    }

    fn query(id: &str) -> Value {
        persisted(
            "playlistPermissions",
            "e43d1d35f231cf289c23c9d9c489f4a4f502e4eda09839c530608f107b6556b8",
            json!({"uri": format!("spotify:playlist:{id}")}),
        )
    }

    async fn read(reader: &Reader, id: &str) -> Result<Access, ApiError> {
        parse(&answer(reader.query(&query(id)).await)?)
    }

    fn revision(permission: &Value, expected: Level) -> Result<&str, ApiError> {
        if Level::from_value(&permission["permissionLevel"]) != Some(expected) {
            return Err(invalid());
        }
        permission["revision"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(invalid)
    }

    pub async fn run(
        reader: &Reader,
        account: Option<&str>,
        id: &str,
        change: &Change,
    ) -> Result<Access, ApiError> {
        let mut access = read(reader, id).await?;
        let old = access.base;
        if !access.apply(change) {
            return Err(invalid());
        }
        match change {
            Change::Read => return Ok(access),
            Change::Base(level) => {
                let get = json!({"playlistPermission":{"id":id,"action":"base"}});
                let current = answer(reader.query(&get).await)?;
                let revision = revision(&current, old)?;
                if *level == Level::Blocked {
                    // Spotify also takes the playlist off the profile when making it private.
                    let unpublish = crate::free_playlist_edits::published_query(
                        account.ok_or(ApiError::NotSignedIn)?,
                        &format!("spotify:playlist:{id}"),
                        false,
                    );
                    answer(reader.query(&unpublish).await)?;
                }
                let post = json!({"playlistPermission":{"id":id,"action":"setBase","revision":revision,"level":level.name()}});
                answer(reader.query(&post).await)?;
            }
        }
        // A successful write may precede the GraphQL view. Keep the accepted
        // change if that view is still behind, even if the refresh fails.
        for delay in [0, 450, 1200] {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            if let Ok(fresh) = read(reader, id).await
                && fresh.base == access.base
            {
                return Ok(fresh);
            }
        }
        Ok(access)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn recorded_permissions_gate_each_direction() {
            let mut body: Value =
                serde_json::from_str(include_str!("testdata/free/playlist-access.json")).unwrap();
            let mut access = parse(&body).unwrap();
            assert_eq!(access.toggle(), Some(Level::Blocked));
            assert!(access.apply(&Change::Base(Level::Blocked)));
            assert_eq!(access.toggle(), Some(Level::Viewer));
            assert!(!access.apply(&Change::Base(Level::Contributor)));
            let current: Value =
                serde_json::from_str(include_str!("testdata/free/playlist-base.json")).unwrap();
            assert_eq!(revision(&current, Level::Viewer).unwrap(), "revision1");
            assert!(revision(&current, Level::Blocked).is_err());
            body["data"]["playlistV2"]["currentUserCapabilities"]["grantableLevel"] = json!([]);
            assert_eq!(parse(&body).unwrap().toggle(), None);
            assert!(parse(&json!({})).is_err());
            assert!(parse(&json!({"errors":[{}]})).is_err());
            assert_eq!(query("p")["variables"], json!({"uri":"spotify:playlist:p"}));
        }
    }
}
