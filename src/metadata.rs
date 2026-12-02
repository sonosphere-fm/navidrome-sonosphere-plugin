use nd_pdk::metadata::{
    AlbumImagesProvider, AlbumImagesResponse, AlbumInfoResponse, AlbumRequest,
    ArtistBiographyProvider, ArtistBiographyResponse, ArtistImagesProvider, ArtistImagesResponse,
    ArtistRequest, ArtistTopSongsProvider, ArtistURLProvider, ArtistURLResponse, Error,
    SimilarArtistsProvider, SimilarArtistsRequest, SimilarArtistsResponse, TopSongsRequest,
    TopSongsResponse,
};
use nd_pdk::types::{ArtistRef, SongRef};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use crate::client::{lastfm_read, metadata_error, parse_response, AppError};
use crate::config::{cache_ttl_seconds, NEGATIVE_TTL};
use crate::model::{
    AlbumInfoResponse as ApiAlbumInfo, ArtistInfoResponse, SimilarArtistsResponse as ApiSimilar,
    TopTracksResponse,
};
use crate::util::{images, kv_get_bytes, kv_set_bytes, plain_text, sonosphere_url};
use crate::SonospherePlugin;

fn respond<T: Default>(result: Result<Option<T>, AppError>) -> Result<T, Error> {
    match result {
        Ok(Some(value)) => Ok(value),
        Ok(None) => Ok(T::default()),
        Err(err) => Err(metadata_error(err)),
    }
}

fn metadata_key(method: &str, params: &[(&str, &str)]) -> String {
    let mut hash = Sha256::new();
    for (name, value) in params {
        let value = value.trim().to_lowercase();
        hash.update(name.as_bytes());
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }
    format!("metadata:{method}:{:x}", hash.finalize())
}

fn fetch<T: DeserializeOwned>(
    method: &str,
    params: &[(&str, &str)],
    useful: impl Fn(&T) -> bool,
) -> Result<Option<T>, AppError> {
    let key = metadata_key(method, params);
    fetch_cached(
        kv_get_bytes(&key),
        || lastfm_read(method, params),
        |body, found| {
            let ttl = if found {
                cache_ttl_seconds()
            } else {
                NEGATIVE_TTL
            };
            kv_set_bytes(&key, body, ttl);
        },
        useful,
    )
}

fn fetch_cached<T: DeserializeOwned>(
    cached: Option<Vec<u8>>,
    request: impl FnOnce() -> Result<Vec<u8>, AppError>,
    store: impl FnOnce(Vec<u8>, bool),
    useful: impl Fn(&T) -> bool,
) -> Result<Option<T>, AppError> {
    if let Some(bytes) = cached {
        if let Ok(parsed) = parse_response::<T>(&bytes) {
            return Ok(parsed.filter(&useful));
        }
    }

    let body = match request() {
        Ok(body) => body,
        Err(AppError::NotFound) => b"null".to_vec(),
        Err(err) => return Err(err),
    };
    let parsed = parse_response::<T>(&body)?.filter(useful);
    if parsed.is_some() {
        store(body, true);
    } else {
        store(b"null".to_vec(), false);
    }
    Ok(parsed)
}

fn artist_info(name: &str) -> Result<Option<ArtistInfoResponse>, AppError> {
    fetch::<ArtistInfoResponse>("artist.getinfo", &[("artist", name)], |response| {
        !response.artist.name.is_empty()
            || !response.artist.url.is_empty()
            || !response.artist.image.is_empty()
            || !response.artist.bio.content.is_empty()
            || !response.artist.bio.summary.is_empty()
    })
}

fn album_info(name: &str, artist: &str) -> Result<Option<ApiAlbumInfo>, AppError> {
    fetch(
        "album.getinfo",
        &[("album", name), ("artist", artist)],
        useful_album,
    )
}

fn useful_album(response: &ApiAlbumInfo) -> bool {
    let album = &response.album;
    !album.name.is_empty()
        || !album.mbid.is_empty()
        || !album.url.is_empty()
        || !album.image.is_empty()
        || !album.wiki.content.is_empty()
        || !album.wiki.summary.is_empty()
}

impl ArtistURLProvider for SonospherePlugin {
    fn get_artist_url(&self, req: ArtistRequest) -> Result<ArtistURLResponse, Error> {
        respond(artist_info(&req.name).map(|info| {
            info.map(|info| ArtistURLResponse {
                url: sonosphere_url(&info.artist.url, &req.name),
            })
        }))
    }
}

impl ArtistBiographyProvider for SonospherePlugin {
    fn get_artist_biography(&self, req: ArtistRequest) -> Result<ArtistBiographyResponse, Error> {
        respond(artist_info(&req.name).map(|info| {
            info.and_then(|info| {
                let bio = &info.artist.bio;
                let text = plain_text(&bio.content);
                let text = if text.is_empty() {
                    plain_text(&bio.summary)
                } else {
                    text
                };
                if text.is_empty() {
                    None
                } else {
                    Some(ArtistBiographyResponse { biography: text })
                }
            })
        }))
    }
}

impl ArtistImagesProvider for SonospherePlugin {
    fn get_artist_images(&self, req: ArtistRequest) -> Result<ArtistImagesResponse, Error> {
        respond(artist_info(&req.name).map(|info| {
            info.map(|info| ArtistImagesResponse {
                images: images(&info.artist.image),
            })
        }))
    }
}

impl SimilarArtistsProvider for SonospherePlugin {
    fn get_similar_artists(
        &self,
        req: SimilarArtistsRequest,
    ) -> Result<SimilarArtistsResponse, Error> {
        let limit = if req.limit > 0 { req.limit } else { 50 };
        let result = fetch::<ApiSimilar>(
            "artist.getsimilar",
            &[("artist", &req.name), ("limit", &limit.to_string())],
            |response| !response.similar_artists.artist.is_empty(),
        )
        .map(|result| {
            result.map(|response| {
                let artists = response
                    .similar_artists
                    .artist
                    .into_iter()
                    .filter(|artist| !artist.name.is_empty())
                    .take(limit as usize)
                    .map(|artist| ArtistRef {
                        name: artist.name,
                        mbid: artist.mbid,
                        ..Default::default()
                    })
                    .collect();
                SimilarArtistsResponse { artists }
            })
        });
        respond(result)
    }
}

impl ArtistTopSongsProvider for SonospherePlugin {
    fn get_artist_top_songs(&self, req: TopSongsRequest) -> Result<TopSongsResponse, Error> {
        let count = if req.count > 0 { req.count } else { 10 };
        let limit = count.to_string();
        let result = fetch::<TopTracksResponse>(
            "artist.gettoptracks",
            &[("artist", &req.name), ("limit", &limit)],
            |response| !response.top_tracks.track.is_empty(),
        )
        .map(|result| {
            result.map(|response| TopSongsResponse {
                songs: response
                    .top_tracks
                    .track
                    .into_iter()
                    .filter(|track| !track.name.is_empty())
                    .take(count as usize)
                    .map(|track| SongRef {
                        name: track.name,
                        mbid: track.mbid,
                        artist: track.artist.name,
                        ..Default::default()
                    })
                    .collect(),
            })
        });
        respond(result)
    }
}

fn build_album_info(info: ApiAlbumInfo, req: &AlbumRequest) -> AlbumInfoResponse {
    let description = plain_text(&info.album.wiki.content);
    let description = if description.is_empty() {
        plain_text(&info.album.wiki.summary)
    } else {
        description
    };
    let name = if info.album.name.is_empty() {
        req.name.clone()
    } else {
        info.album.name
    };
    AlbumInfoResponse {
        name,
        mbid: info.album.mbid,
        url: sonosphere_url(&info.album.url, &req.name),
        description,
    }
}

// Custom export: returning a JSON null is the host's "not found" signal for
// album info; an empty response object would be stored as a real (blank) value.
#[extism_pdk::plugin_fn]
pub fn nd_get_album_info(
    req: extism_pdk::Json<AlbumRequest>,
) -> extism_pdk::FnResult<extism_pdk::Json<Option<AlbumInfoResponse>>> {
    let req = req.into_inner();
    let result = album_info(&req.name, &req.artist)?.map(|info| build_album_info(info, &req));
    Ok(extism_pdk::Json(result))
}

impl AlbumImagesProvider for SonospherePlugin {
    fn get_album_images(&self, req: AlbumRequest) -> Result<AlbumImagesResponse, Error> {
        respond(album_info(&req.name, &req.artist).map(|info| {
            info.map(|info| AlbumImagesResponse {
                images: images(&info.album.image),
            })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_keys_keep_album_artist_boundaries_and_request_limits() {
        let album_key =
            |name, artist| metadata_key("album.getinfo", &[("album", name), ("artist", artist)]);
        assert_ne!(album_key("C", "A:B"), album_key("B:C", "A"));
        assert_eq!(album_key(" Album ", "ARTIST"), album_key("album", "artist"));
        assert!(album_key(&"long".repeat(300), "Artist").len() < 256);
        assert_ne!(
            metadata_key("artist.getsimilar", &[("artist", "A"), ("limit", "10")]),
            metadata_key("artist.getsimilar", &[("artist", "A"), ("limit", "100")])
        );
    }

    #[test]
    fn sparse_album_responses_keep_usable_fields() {
        let req = AlbumRequest {
            name: "Album".to_string(),
            ..Default::default()
        };
        let parsed = parse_response::<ApiAlbumInfo>(
            br#"{"album":{"wiki":{"summary":"<p>Summary only</p>"}}}"#,
        )
        .unwrap()
        .filter(useful_album)
        .unwrap();
        let info = build_album_info(parsed, &req);
        assert_eq!(info.description, "Summary only");
        assert_eq!(info.name, "Album");
        for (body, useful) in [
            (r#"{"album":{"mbid":"some-id"}}"#, true),
            (r#"{"album":{}}"#, false),
            (" null ", false),
        ] {
            assert_eq!(
                parse_response::<ApiAlbumInfo>(body.as_bytes())
                    .unwrap()
                    .filter(useful_album)
                    .is_some(),
                useful
            );
        }
        assert!(parse_response::<ApiAlbumInfo>(br#"{"album":{"image":{}}}"#).is_err());
    }

    #[test]
    fn a_negative_cache_hit_does_not_fetch_or_extend_its_ttl() {
        let cached = fetch_cached(
            Some(b"null".to_vec()),
            || panic!("negative hit must not fetch"),
            |_, _| panic!("negative hit must not extend cache lifetime"),
            useful_album,
        )
        .unwrap();
        assert!(cached.is_none());
    }

    #[test]
    fn an_invalid_cached_response_is_replaced_only_by_valid_metadata() {
        let invalid = br#"{"album":{"image":{}}}"#;
        let valid = br#"{"album":{"name":"Album"}}"#;
        let response = fetch_cached(
            Some(invalid.to_vec()),
            || Ok(valid.to_vec()),
            |bytes, found| {
                assert!(found);
                assert_eq!(bytes, valid);
            },
            useful_album,
        )
        .unwrap()
        .unwrap();
        assert_eq!(response.album.name, "Album");

        assert!(fetch_cached(
            None,
            || Ok(invalid.to_vec()),
            |_, _| panic!("invalid response must not be cached"),
            useful_album,
        )
        .is_err());
    }
}
