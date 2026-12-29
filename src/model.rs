use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ImageRef {
    #[serde(rename = "#text", default)]
    pub text: String,
    #[serde(default)]
    pub size: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Bio {
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Similar {
    #[serde(default)]
    pub artist: Vec<ApiArtist>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ApiArtist {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mbid: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub image: Vec<ImageRef>,
    #[serde(default)]
    pub bio: Bio,
}

#[derive(Debug, Default, Deserialize)]
pub struct ArtistInfoResponse {
    #[serde(default)]
    pub artist: ApiArtist,
}

#[derive(Debug, Default, Deserialize)]
pub struct SimilarArtistsResponse {
    #[serde(rename = "similarartists", default)]
    pub similar_artists: Similar,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ApiTrack {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mbid: String,
    #[serde(default)]
    pub artist: ApiArtist,
}

#[derive(Debug, Default, Deserialize)]
pub struct TopTracksResponse {
    #[serde(rename = "toptracks", default)]
    pub top_tracks: Tracks,
}

#[derive(Debug, Default, Deserialize)]
pub struct Tracks {
    #[serde(default)]
    pub track: Vec<ApiTrack>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Wiki {
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub summary: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct ApiAlbum {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mbid: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub wiki: Wiki,
    #[serde(default)]
    pub image: Vec<ImageRef>,
}

#[derive(Debug, Default, Deserialize)]
pub struct AlbumInfoResponse {
    #[serde(default)]
    pub album: ApiAlbum,
}

#[derive(Debug, Serialize)]
pub struct ListenPayload {
    pub listen_type: &'static str,
    pub payload: [ListenItem; 1],
}

#[derive(Debug, Serialize)]
pub struct ListenItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub listened_at: Option<i64>,
    pub track_metadata: ListenTrackMetadata,
}

#[derive(Debug, Serialize)]
pub struct ListenTrackMetadata {
    pub artist_name: String,
    pub track_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_name: Option<String>,
    pub additional_info: ListenAdditionalInfo,
}

#[derive(Debug, Serialize)]
pub struct ListenAdditionalInfo {
    pub submission_client: String,
    pub media_player: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_mbid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_artist_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_mbid: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artist_names: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_mbids: Option<Vec<String>>,
}
