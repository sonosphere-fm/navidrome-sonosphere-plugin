# navidrome-sonosphere-plugin

An unofficial Navidrome plugin that uses [Sonosphere](https://sonosphere.fm) for metadata and scrobbling.

- **Metadata agent:** artist URL, biography, images, similar artists, top songs; album URL, description and images.
- **Scrobbler:** completed plays and now-playing updates. Sonosphere data can be sparse: when a field is empty the plugin returns "not found" so the next configured agent can fill it.

Use Navidrome 0.63.1 or later for per-user scrobbling. Earlier releases omit the username when delivering queued scrobbles, so the plugin cannot look up the user's token or login.

## Installation

1. Download `navidrome-sonosphere-plugin.ndp` from the repository's GitHub Releases page or build it with `make package`.
2. Copy `navidrome-sonosphere-plugin.ndp` into your Navidrome plugins folder (`<data>/plugins/` by default).
3. Add the plugin ID to the metadata agents list, for example:
   ```toml
   Agents = "navidrome-sonosphere-plugin,lastfm"
   ```
4. In Navidrome, go to **Settings → Plugins → navidrome-sonosphere-plugin**, configure credentials, assign the users allowed to scrobble, and enable the plugin.

The `Agents` entry only controls metadata lookups. Leave the plugin out of the list if you only want scrobbling, or put it last to use it only when other agents have nothing.

Plugins with the `users` permission cannot be enabled until at least one user (or "Allow all users") is assigned in the plugin settings.

If upgrading from `sonosphere.ndp`, disable the old plugin and move its archive out of the plugins folder before enabling the new one. Navidrome uses the filename as the plugin ID, so re-enter your credentials and user permissions under the new ID and update any `Agents` entry.

## Credentials

Tokens are the recommended path and need no API account. Create one under Sonosphere **Settings → Applications → Create ListenBrainz token**.

| Setting | Meaning |
|---|---|
| `user_tokens` | `navidromeUser=token,navidromeUser2=token2` — use the Navidrome login name on the left of `=`, even if the Sonosphere username is different. |
| `token` | One shared ListenBrainz token, used when a user has no `user_tokens` entry. All assigned users then scrobble to the same Sonosphere account. |

The optional Last.fm 2.0 password path is attempted only when no token is configured for the user:

| Setting | Meaning |
|---|---|
| `user_logins` | `navidromeUser=sonosphereUsername:password` pairs. |
| `lastfm_username` / `lastfm_password` | One shared Sonosphere login, used as a last resort. |
| `api_key` / `api_secret` | Required for signed 2.0 writes. Create an API account under Sonosphere **Settings → Applications**. |

Credential fields are masked in the form. Their values are still stored in Navidrome's plugin configuration and are accessible to Navidrome admins. Prefer per-user tokens over shared passwords.

## How it works

Metadata is read from `https://sonosphere.fm/2.0/` with `format=json` (public reads, no key needed). Scrobbles go to either `POST https://sonosphere.fm/1/submit-listens` with a token (`single` for completed plays, `playing_now` for now playing), or signed `track.scrobble` / `track.updateNowPlaying` calls on the 2.0 endpoint.

Metadata, authorization results and 2.0 session keys are cached in the plugin's KV store. Completed plays that fail with a temporary error can be retried by Navidrome. If scrobbling fails, confirm that the token entry uses your Navidrome login and that the plugin is enabled for your user.

## Development

This is a Rust plugin built with Navidrome's Rust PDK. Install Rust, Clippy, rustfmt, `zip`, and `unzip`. The first build fetches the pinned PDK and Rust dependencies.

```sh
rustup target add wasm32-wasip1
make check test package
```

`make package` bundles the manifest, WebAssembly, and license into `navidrome-sonosphere-plugin.ndp`. GitHub Actions checks, tests, and builds on every branch push and pull request. The repository contains source code; the generated `.ndp` is ignored by Git and published only as a GitHub Release asset.

To publish a release, commit matching versions in `Cargo.toml`, `Cargo.lock`, and `manifest.json`, then push the matching version tag (currently `v0.1.2`). GitHub Actions publishes the tested package as a GitHub Release asset.

Licensed under the [GNU Affero General Public License v3.0](LICENSE).
