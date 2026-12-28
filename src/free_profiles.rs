//! Public profile pages. A social-list read is tied to the selected tab,
//! never followed recursively. Only Spotify users and artists are navigable.
use crate::model::Page;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Overview,
    Playlists,
    Followers,
    Following,
}
impl Tab {
    pub fn key(self) -> &'static str {
        match self {
            Self::Overview => "profile",
            Self::Playlists => "playlists",
            Self::Followers => "followers",
            Self::Following => "following",
        }
    }
}
pub fn valid_user(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id != "."
        && id != ".."
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub image: Option<String>,
    pub followers: Option<u64>,
    pub following: Option<u64>,
    pub playlist_count: Option<u64>,
    pub rows: Vec<(String, Page)>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub username: String,
    pub name: String,
    pub owner: bool,
    pub contributor: bool,
}
#[cfg(free_helper)]
pub fn members(data: &serde_json::Value) -> Vec<Member> {
    data.pointer("/members/items")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let u = row.pointer("/user/data")?;
            let username = u["username"].as_str().filter(|u| valid_user(u))?;
            Some(Member {
                username: username.into(),
                name: u["name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(username)
                    .into(),
                owner: row["isOwner"].as_bool() == Some(true),
                contributor: row["permissionLevel"].as_str() == Some("CONTRIBUTOR"),
            })
        })
        .collect()
}
#[cfg(free_helper)]
pub fn parse(v: &serde_json::Value, user: &str, tab: Tab) -> Result<Profile, crate::api::ApiError> {
    let mut profile = Profile::default();
    let items = match tab {
        Tab::Overview => {
            if v["uri"]
                .as_str()
                .and_then(|s| s.strip_prefix("spotify:user:"))
                != Some(user)
            {
                return Err(crate::api::ApiError::Decode("missing profile".into()));
            }
            profile.name = v["name"].as_str().unwrap_or(user).into();
            profile.image = v["image_url"]
                .as_str()
                .filter(|url| url.starts_with("https://i.scdn.co/image/"))
                .map(str::to_owned);
            if v["show_follows"].as_bool() != Some(false) {
                profile.followers = v["followers_count"].as_u64();
                profile.following = v["following_count"].as_u64();
            }
            profile.playlist_count = v["total_public_playlists_count"].as_u64();
            v["public_playlists"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
        }
        Tab::Playlists => v["public_playlists"]
            .as_array()
            .ok_or_else(|| crate::api::ApiError::Decode("missing public playlists".into()))?
            .as_slice(),
        _ => v["profiles"]
            .as_array()
            .ok_or_else(|| crate::api::ApiError::Decode("missing profile list".into()))?
            .as_slice(),
    };
    profile.rows = items
        .iter()
        .filter_map(|row| {
            let name = row["name"].as_str().filter(|s| !s.is_empty())?;
            let uri = row["uri"].as_str()?;
            let target = if matches!(tab, Tab::Overview | Tab::Playlists) {
                Page::Playlist(uri.strip_prefix("spotify:playlist:")?.into())
            } else if let Some(user) = uri.strip_prefix("spotify:user:").filter(|u| valid_user(u)) {
                Page::Profile(user.into(), Tab::Overview)
            } else {
                Page::Artist(uri.strip_prefix("spotify:artist:")?.into())
            };
            Some((name.into(), target))
        })
        .collect();
    Ok(profile)
}
#[cfg(all(test, free_helper))]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    #[test]
    fn profile_artwork_uses_only_spotify_images() {
        let mut profile =
            json!({"uri":"spotify:user:person", "image_url":"https://example.org/image/1"});
        assert!(
            parse(&profile, "person", Tab::Overview)
                .unwrap()
                .image
                .is_none()
        );
        let url = "https://i.scdn.co/image/1";
        profile["image_url"] = json!(url);
        assert_eq!(
            parse(&profile, "person", Tab::Overview)
                .unwrap()
                .image
                .as_deref(),
            Some(url)
        );
    }
    #[test]
    fn shared_playlist_roles_do_not_mistake_every_contributor_for_the_owner() {
        let v: Value =
            serde_json::from_str(include_str!("testdata/free/playlist-members.json")).unwrap();
        let playlist = crate::free_reads::playlist(&v).unwrap();
        let roles: Vec<_> = playlist
            .web_members
            .iter()
            .map(|m| (m.username.as_str(), m.owner, m.contributor))
            .collect();
        assert_eq!(roles, [("person1", true, true), ("person2", false, true)]);
        assert!(members(&Value::Null).is_empty());
    }
    #[test]
    fn profile_and_social_rows_have_distinct_destinations() {
        let v: Value =
            serde_json::from_str(include_str!("testdata/free/profile-page.json")).unwrap();
        let p = parse(&v["profile"], "person", Tab::Overview).unwrap();
        assert_eq!(p.name, "Person 1");
        assert_eq!(p.playlist_count, Some(2));
        let all = parse(&v["playlists"], "person", Tab::Playlists).unwrap();
        assert_eq!(all.rows.len(), 2);
        assert!(all.rows.iter().all(|(_, p)| matches!(p, Page::Playlist(_))));
        assert!(parse(&v["list"], "person", Tab::Playlists).is_err());
        let page = Page::Profile("person".into(), Tab::Playlists);
        assert_eq!(Page::decode(&page.encode()), Some(page));
        let mut hidden = v["profile"].clone();
        hidden["show_follows"] = json!(false);
        let hidden = parse(&hidden, "person", Tab::Overview).unwrap();
        assert!(hidden.followers.is_none() && hidden.following.is_none());
        assert!(matches!(&p.rows[0].1, Page::Playlist(_)));
        assert!(parse(&v["profile"], "other", Tab::Overview).is_err());
        let list = parse(&v["list"], "person", Tab::Followers).unwrap();
        assert!(matches!(&list.rows[0].1, Page::Profile(_, Tab::Overview)));
        assert!(
            parse(&json!({"profiles":[]}), "person", Tab::Following)
                .unwrap()
                .rows
                .is_empty()
        );
        assert!(parse(&json!({}), "person", Tab::Following).is_err());
    }
    #[test]
    fn public_user_is_one_safe_path_segment() {
        for id in ["", ".", "..", "a/b", "b?c", "a%2Fb"] {
            assert!(!valid_user(id))
        }
        assert!(valid_user("a-b.c_1"));
    }
}
