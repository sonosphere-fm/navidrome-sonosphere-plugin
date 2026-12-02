use nd_pdk::host::config;

pub const API_BASE: &str = "https://sonosphere.fm/2.0/";
pub const LB_BASE: &str = "https://sonosphere.fm/1/";
pub const SITE_HOST: &str = "sonosphere.fm";
pub const USER_AGENT: &str = concat!(env!("CARGO_PKG_NAME"), "/", env!("CARGO_PKG_VERSION"));
pub const NEGATIVE_TTL: i64 = 2 * 60 * 60;
pub const AUTH_TTL: i64 = 60 * 60;

pub const USER_TOKENS: &str = "user_tokens";
pub const SHARED_TOKEN: &str = "token";
pub const USER_LOGINS: &str = "user_logins";
pub const SHARED_USER: &str = "lastfm_username";
pub const SHARED_PASSWORD: &str = "lastfm_password";
pub const API_KEY: &str = "api_key";
pub const API_SECRET: &str = "api_secret";
pub const CACHE_DAYS: &str = "cache_ttl_days";

#[derive(Default)]
pub struct Credentials {
    pub token: String,
    pub username: String,
    pub password: String,
}

impl Credentials {
    pub fn is_empty(&self) -> bool {
        self.token.is_empty() && self.password.is_empty()
    }

    pub fn use_token(&self) -> bool {
        !self.token.is_empty()
    }
}

pub fn config_string(key: &str) -> String {
    config::get(key)
        .ok()
        .flatten()
        .unwrap_or_default()
        .trim()
        .to_string()
}

pub fn cache_ttl_seconds() -> i64 {
    let days = config::get_int(CACHE_DAYS)
        .ok()
        .flatten()
        .filter(|days| *days > 0)
        .unwrap_or(7);
    days.saturating_mul(24 * 60 * 60)
}

pub fn credentials_for(navidrome_user: &str) -> Credentials {
    credentials_from(navidrome_user, config_string)
}

fn credentials_from(navidrome_user: &str, get: impl Fn(&str) -> String) -> Credentials {
    let user_key = navidrome_user.trim().to_lowercase();
    if user_key.is_empty() {
        return Credentials::default();
    }

    if let Some(token) = find_pair(&get(USER_TOKENS), &user_key) {
        return Credentials {
            token: token.to_string(),
            ..Default::default()
        };
    }
    let shared = get(SHARED_TOKEN);
    if !shared.is_empty() {
        return Credentials {
            token: shared,
            ..Default::default()
        };
    }
    if let Some(login) = find_pair(&get(USER_LOGINS), &user_key) {
        if let Some((user, password)) = login.split_once(':') {
            if !user.is_empty() && !password.is_empty() {
                return Credentials {
                    username: user.to_string(),
                    password: password.to_string(),
                    ..Default::default()
                };
            }
        }
    }
    let user = get(SHARED_USER);
    let password = get(SHARED_PASSWORD);
    if !user.is_empty() && !password.is_empty() {
        return Credentials {
            username: user,
            password,
            ..Default::default()
        };
    }
    Credentials::default()
}

fn find_pair<'a>(raw: &'a str, user_key: &str) -> Option<&'a str> {
    // The last nonempty entry wins when the same username appears twice.
    raw.rsplit(',').find_map(|item| {
        let (key, value) = item.split_once('=')?;
        let value = value.trim();
        (!value.is_empty() && key.trim().to_lowercase() == user_key).then_some(value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_are_case_insensitive_and_keep_values() {
        let pairs = "alice=old,Alice=tok=en, bob=second ,alice=";
        assert_eq!(find_pair(pairs, "alice"), Some("tok=en"));
        assert_eq!(find_pair(pairs, "bob"), Some("second"));
    }

    #[test]
    fn malformed_pairs_are_ignored() {
        assert_eq!(find_pair("alice,=x,bob=", "alice"), None);
        assert_eq!(find_pair("alice,=x,bob=", "bob"), None);
    }

    #[test]
    fn resolves_credentials_in_order_for_the_navidrome_user() {
        let get = |key: &str| match key {
            USER_TOKENS => "edi=personal-token",
            SHARED_TOKEN => "shared-token",
            USER_LOGINS => "edi=sonosphere-user:password:with-colon",
            SHARED_USER => "shared-account",
            SHARED_PASSWORD => "shared-password",
            _ => "",
        };
        assert_eq!(
            credentials_from(" EDI ", |key| get(key).to_string()).token,
            "personal-token"
        );
        assert_eq!(
            credentials_from("other", |key| get(key).to_string()).token,
            "shared-token"
        );

        let without_tokens = |key: &str| match key {
            USER_TOKENS | SHARED_TOKEN => String::new(),
            _ => get(key).to_string(),
        };
        let personal = credentials_from("edi", without_tokens);
        assert_eq!(personal.username, "sonosphere-user");
        assert_eq!(personal.password, "password:with-colon");
        let shared = credentials_from("other", without_tokens);
        assert_eq!(shared.username, "shared-account");
        assert_eq!(shared.password, "shared-password");
    }

    #[test]
    fn does_not_use_shared_credentials_without_a_navidrome_username() {
        assert!(credentials_from(" ", |_| panic!("config should not be read")).is_empty());
    }
}
