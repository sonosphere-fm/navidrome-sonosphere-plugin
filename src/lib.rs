//! Sonosphere metadata and scrobbling plugin for Navidrome.
//!
//! Metadata comes from Sonosphere's Last.fm-compatible 2.0 reads; scrobbles go
//! to its ListenBrainz-compatible 1.0 endpoint, with an optional signed 2.0
//! username/password fallback.

mod client;
mod config;
mod metadata;
mod model;
mod scrobbler;
mod util;

#[derive(Default)]
pub struct SonospherePlugin;

nd_pdk::register_scrobbler!(SonospherePlugin);
nd_pdk::register_metadata_artist_url!(SonospherePlugin);
nd_pdk::register_metadata_artist_biography!(SonospherePlugin);
nd_pdk::register_metadata_artist_images!(SonospherePlugin);
nd_pdk::register_metadata_similar_artists!(SonospherePlugin);
nd_pdk::register_metadata_artist_top_songs!(SonospherePlugin);
nd_pdk::register_metadata_album_images!(SonospherePlugin);

#[cfg(test)]
mod tests {
    #[test]
    fn package_identity_matches_manifest() {
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../manifest.json")).unwrap();
        assert_eq!(manifest["name"], env!("CARGO_PKG_NAME"));
        assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    }
}
