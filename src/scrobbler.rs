use nd_pdk::host::kvstore;
use nd_pdk::scrobbler::{
    Error, IsAuthorizedRequest, NowPlayingRequest, PlaybackReportRequest, ScrobbleRequest,
    Scrobbler, TrackInfo, SCROBBLER_ERROR_NOT_AUTHORIZED,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::client::{
    api_credentials, lastfm_write, listen_request, parse_response, scrobbler_error, sign, AppError,
};
use crate::config::{credentials_for, Credentials, AUTH_TTL, NEGATIVE_TTL, USER_AGENT};
use crate::model::{ListenAdditionalInfo, ListenItem, ListenPayload, ListenTrackMetadata};
use crate::util::{kv_get, kv_set};

fn auth_cache_key(username: &str) -> String {
    format!("auth:{}", username.trim().to_lowercase())
}

#[derive(Serialize, Deserialize)]
struct CachedAuthorization {
    token_fingerprint: [u8; 32],
    authorized: bool,
}

fn token_fingerprint(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

#[derive(Serialize, Deserialize)]
struct CachedSession {
    account: String,
    api_key: String,
    session_key: String,
}

fn session_cache_key(username: &str) -> String {
    format!("session:{}", username.trim().to_lowercase())
}

fn session_key(
    cache_key: &str,
    cred: &Credentials,
    api_key: &str,
    api_secret: &str,
) -> Result<String, AppError> {
    if let Some(cached) = kv_get::<CachedSession>(cache_key) {
        if cached.account == cred.username && cached.api_key == api_key {
            return Ok(cached.session_key);
        }
    }

    refresh_session(cache_key, cred, api_key, api_secret)
}

fn refresh_session(
    cache_key: &str,
    cred: &Credentials,
    api_key: &str,
    api_secret: &str,
) -> Result<String, AppError> {
    let mut params = vec![
        ("method".to_string(), "auth.getMobileSession".to_string()),
        ("api_key".to_string(), api_key.to_string()),
        ("username".to_string(), cred.username.clone()),
        ("password".to_string(), cred.password.clone()),
    ];
    sign(&mut params, api_secret);
    let body = lastfm_write(&params)?;
    let value = parse_response::<serde_json::Value>(&body)?.unwrap_or_default();
    let session = value
        .get("session")
        .and_then(|session| session.get("key"))
        .and_then(|key| key.as_str())
        .unwrap_or_default();
    if session.is_empty() {
        return Err(AppError::Remote {
            code: 401,
            retry_after: 0,
        });
    }
    let cached = CachedSession {
        account: cred.username.clone(),
        api_key: api_key.to_string(),
        session_key: session.to_string(),
    };
    kv_set(cache_key, &cached, AUTH_TTL);
    Ok(session.to_string())
}

fn primary_artist(track: &TrackInfo) -> &str {
    track
        .artists
        .iter()
        .find(|artist| !artist.name.is_empty())
        .map(|artist| artist.name.as_str())
        .or((!track.artist.is_empty()).then_some(track.artist.as_str()))
        .unwrap_or(&track.album_artist)
}

fn artist_names(track: &TrackInfo) -> Vec<String> {
    track
        .artists
        .iter()
        .map(|artist| artist.name.clone())
        .filter(|name| !name.is_empty())
        .collect()
}

fn album_artist(track: &TrackInfo) -> Option<&str> {
    track
        .album_artists
        .iter()
        .map(|artist| artist.name.as_str())
        .chain([track.album_artist.as_str()])
        .find(|name| !name.is_empty())
}

fn listen_item(track: &TrackInfo, listened_at: Option<i64>) -> ListenItem {
    let artist_mbids: Vec<String> = track
        .artists
        .iter()
        .filter(|artist| !artist.mbid.is_empty())
        .map(|artist| artist.mbid.clone())
        .collect();
    let release_name = if track.album.is_empty() {
        None
    } else {
        Some(track.album.clone())
    };
    ListenItem {
        listened_at,
        track_metadata: ListenTrackMetadata {
            artist_name: primary_artist(track).to_string(),
            track_name: track.title.clone(),
            release_name,
            additional_info: ListenAdditionalInfo {
                submission_client: USER_AGENT.to_string(),
                media_player: "Navidrome".to_string(),
                duration: if track.duration > 0.0 {
                    Some(track.duration as i64)
                } else {
                    None
                },
                recording_mbid: if track.mbz_recording_id.is_empty() {
                    None
                } else {
                    Some(track.mbz_recording_id.clone())
                },
                release_artist_name: album_artist(track).map(str::to_string),
                release_mbid: if track.mbz_album_id.is_empty() {
                    None
                } else {
                    Some(track.mbz_album_id.clone())
                },
                artist_names: artist_names(track),
                artist_mbids: if artist_mbids.is_empty() {
                    None
                } else {
                    Some(artist_mbids)
                },
            },
        },
    }
}

fn listen_payload(track: &TrackInfo, timestamp: Option<i64>) -> ListenPayload {
    ListenPayload {
        listen_type: if timestamp.is_some() {
            "single"
        } else {
            "playing_now"
        },
        payload: [listen_item(track, timestamp)],
    }
}

fn submit_listen(token: &str, track: &TrackInfo, timestamp: Option<i64>) -> Result<(), AppError> {
    let payload = listen_payload(track, timestamp);
    let body = serde_json::to_vec(&payload)
        .map_err(|err| AppError::Message(format!("cannot build listen payload: {err}")))?;
    listen_request("submit-listens", "POST", token, Some(body))?;
    Ok(())
}

fn signed_track_params(
    method: &str,
    track: &TrackInfo,
    timestamp: Option<i64>,
    key: &str,
    session: &str,
) -> Vec<(String, String)> {
    let mut params = vec![
        ("method".to_string(), method.to_string()),
        ("api_key".to_string(), key.to_string()),
        ("sk".to_string(), session.to_string()),
        ("artist".to_string(), primary_artist(track).to_string()),
        ("track".to_string(), track.title.clone()),
    ];
    if !track.album.is_empty() {
        params.push(("album".to_string(), track.album.clone()));
        if let Some(name) = album_artist(track) {
            params.push(("albumArtist".to_string(), name.to_string()));
        }
        if !track.mbz_album_id.is_empty() {
            params.push(("mbidRelease".to_string(), track.mbz_album_id.clone()));
        }
    }
    let names = artist_names(track);
    if names.len() > 1 {
        params.push((
            "guests".to_string(),
            serde_json::json!(names[1..]).to_string(),
        ));
    }
    if track.duration > 0.0 {
        params.push(("duration".to_string(), (track.duration as i64).to_string()));
    }
    if !track.mbz_recording_id.is_empty() {
        params.push(("mbid".to_string(), track.mbz_recording_id.clone()));
    }
    if let Some(timestamp) = timestamp {
        params.push(("timestamp".to_string(), timestamp.to_string()));
    }
    params
}

fn submit(username: &str, track: &TrackInfo, timestamp: Option<i64>) -> Result<(), Error> {
    let cred = credentials_for(username);
    if cred.is_empty() {
        return Err(Error::new(SCROBBLER_ERROR_NOT_AUTHORIZED));
    }

    if cred.use_token() {
        let result = submit_listen(&cred.token, track, timestamp);
        if result.as_ref().is_err_and(|err| err.is_auth_error()) {
            let cached = CachedAuthorization {
                token_fingerprint: token_fingerprint(&cred.token),
                authorized: false,
            };
            kv_set(&auth_cache_key(username), &cached, AUTH_TTL);
        }
        return result.map_err(scrobbler_error);
    }

    let (key, secret) = api_credentials()?;
    let cache_key = session_cache_key(username);
    let session = session_key(&cache_key, &cred, &key, &secret)?;
    let method = if timestamp.is_some() {
        "track.scrobble"
    } else {
        "track.updateNowPlaying"
    };
    let send = |session| {
        let mut params = signed_track_params(method, track, timestamp, &key, session);
        sign(&mut params, &secret);
        lastfm_write(&params).map(|_| ())
    };
    let result = send(&session);
    if matches!(result, Err(AppError::Remote { code: 9, .. })) {
        // The server explicitly rejected this session; it did not record the play.
        if let Err(err) = kvstore::delete(&cache_key) {
            extism_pdk::warn!("Could not clear expired session: {err}");
        }
        let refreshed = refresh_session(&cache_key, &cred, &key, &secret)?;
        return send(&refreshed).map_err(scrobbler_error);
    }
    result.map_err(scrobbler_error)
}

impl Scrobbler for crate::SonospherePlugin {
    fn is_authorized(&self, req: IsAuthorizedRequest) -> Result<bool, Error> {
        let cred = credentials_for(&req.username);
        if cred.is_empty() {
            return Ok(false);
        }
        if !cred.use_token() {
            let (key, secret) = api_credentials()?;
            return match session_key(&session_cache_key(&req.username), &cred, &key, &secret) {
                Ok(_) => Ok(true),
                Err(err) if err.is_auth_error() => Ok(false),
                Err(err) => Err(scrobbler_error(err)),
            };
        }

        let cache_key = auth_cache_key(&req.username);
        let token_fingerprint = token_fingerprint(&cred.token);
        if let Some(cached) = kv_get::<CachedAuthorization>(&cache_key) {
            if cached.token_fingerprint == token_fingerprint {
                return Ok(cached.authorized);
            }
        }
        let authorized = match listen_request("validate-token", "GET", &cred.token, None) {
            Ok(response) => response.valid.ok_or_else(|| {
                scrobbler_error(AppError::Message(
                    "Sonosphere token validation did not return a result".to_string(),
                ))
            })?,
            Err(err) if err.is_auth_error() => false,
            Err(err) => return Err(scrobbler_error(err)),
        };
        kv_set(
            &cache_key,
            &CachedAuthorization {
                token_fingerprint,
                authorized,
            },
            if authorized { AUTH_TTL } else { NEGATIVE_TTL },
        );
        Ok(authorized)
    }

    fn scrobble(&self, req: ScrobbleRequest) -> Result<(), Error> {
        submit(&req.username, &req.track, Some(req.timestamp))
    }

    fn now_playing(&self, req: NowPlayingRequest) -> Result<(), Error> {
        submit(&req.username, &req.track, None)
    }

    fn playback_report(&self, _req: PlaybackReportRequest) -> Result<(), Error> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nd_pdk::types::ArtistRef;

    #[test]
    fn token_rotation_does_not_reuse_cached_authorization() {
        let cached = CachedAuthorization {
            token_fingerprint: token_fingerprint("old-test-token"),
            authorized: false,
        };
        let bytes = serde_json::to_vec(&cached).unwrap();
        let cached: CachedAuthorization = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            cached.token_fingerprint,
            token_fingerprint("old-test-token")
        );
        assert_ne!(
            cached.token_fingerprint,
            token_fingerprint("new-test-token")
        );
        assert!(serde_json::from_slice::<CachedAuthorization>(b"false").is_err());
    }

    fn track() -> TrackInfo {
        TrackInfo {
            title: "Song".to_string(),
            album: "Album".to_string(),
            artist: "Display • Name".to_string(),
            duration: 180.7,
            mbz_recording_id: "rec-id".to_string(),
            mbz_album_id: "rel-id".to_string(),
            artists: vec![
                ArtistRef {
                    name: "First".to_string(),
                    mbid: "artist-id".to_string(),
                    ..Default::default()
                },
                ArtistRef {
                    name: "Second".to_string(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn uses_the_first_structured_artist_not_the_display_string() {
        assert_eq!(primary_artist(&track()), "First");
    }

    #[test]
    fn artist_uses_first_nonempty_name_and_falls_back_to_album_artist() {
        let mut track = track();
        track.artists[0].name.clear();
        assert_eq!(primary_artist(&track), "Second");
        track.artists.clear();
        assert_eq!(primary_artist(&track), "Display • Name");
        track.artist.clear();
        track.album_artist = "Album artist".to_string();
        assert_eq!(primary_artist(&track), "Album artist");
    }

    #[test]
    fn album_artist_prefers_the_structured_name_over_the_display_string() {
        let mut track = track();
        assert_eq!(album_artist(&track), None);
        track.album_artist = "Composer • Lyricist".to_string();
        assert_eq!(album_artist(&track), Some("Composer • Lyricist"));
        track.album_artists = vec![ArtistRef {
            name: "Composer".to_string(),
            ..Default::default()
        }];
        assert_eq!(album_artist(&track), Some("Composer"));
    }

    #[test]
    fn both_submission_paths_send_the_album_artist() {
        let mut track = track();
        track.album_artist = "Various Artists".to_string();
        let payload = serde_json::to_value(listen_payload(&track, Some(1234))).unwrap();
        let info = &payload["payload"][0]["track_metadata"]["additional_info"];
        assert_eq!(info["release_artist_name"], "Various Artists");
        let params = signed_track_params("track.scrobble", &track, Some(1234), "key", "session");
        assert!(params.contains(&("albumArtist".to_string(), "Various Artists".to_string())));
    }

    #[test]
    fn both_submission_paths_send_every_artist_and_the_release() {
        let payload = serde_json::to_value(listen_payload(&track(), Some(1234))).unwrap();
        let info = &payload["payload"][0]["track_metadata"]["additional_info"];
        assert_eq!(info["artist_names"], serde_json::json!(["First", "Second"]));
        assert_eq!(info["release_mbid"], "rel-id");
        let params = signed_track_params("track.scrobble", &track(), Some(1234), "key", "session");
        assert!(params.contains(&("guests".to_string(), "[\"Second\"]".to_string())));
        assert!(params.contains(&("mbidRelease".to_string(), "rel-id".to_string())));
    }

    #[test]
    fn now_playing_omits_listened_at_but_keeps_mbids() {
        let payload = serde_json::to_value(listen_payload(&track(), None)).unwrap();
        assert_eq!(payload["listen_type"], "playing_now");
        let value = &payload["payload"][0];
        assert!(value.get("listened_at").is_none());
        let metadata = value.get("track_metadata").unwrap();
        assert_eq!(metadata.get("artist_name").unwrap(), "First");
        let info = metadata.get("additional_info").unwrap();
        assert_eq!(info.get("recording_mbid").unwrap(), "rec-id");
        assert_eq!(info.get("duration").unwrap(), 180);
    }

    #[test]
    fn completed_listen_sends_one_track_with_its_timestamp() {
        let payload = serde_json::to_value(listen_payload(&track(), Some(1234))).unwrap();
        assert_eq!(payload["listen_type"], "single");
        let items = payload["payload"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["listened_at"], 1234);
        assert_eq!(items[0]["track_metadata"]["track_name"], "Song");
    }

    #[test]
    fn signed_scrobble_includes_timestamp_and_sk() {
        let params = signed_track_params("track.scrobble", &track(), Some(1234), "key", "session");
        assert!(params.contains(&("timestamp".to_string(), "1234".to_string())));
        assert!(params.contains(&("sk".to_string(), "session".to_string())));
    }
}
