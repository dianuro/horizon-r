//! LittleSkin and other Yggdrasil-compatible accounts: the API root metadata, password sign-in,
//! token validation and refresh, profiles/textures, and the account saved in the launcher.
//!
//! The password is used only by the authenticate request and is never stored or logged. Tokens
//! live in the keychain (or the encrypted secrets file), in their own item, never in
//! `accounts.json`.

use super::*;
use base64::Engine as _;

/// LittleSkin's Yggdrasil API root (`https://littleskin.cn/api/yggdrasil`).
pub const LITTLESKIN_ROOT: &str = "https://littleskin.cn/api/yggdrasil";

/// One profile of a Yggdrasil account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProfileInfo {
    pub id: String,
    pub name: String,
}

/// What the API root says about itself: the texture hosts and the key that signs `textures`
/// properties.
pub(super) struct Server {
    pub root: String,
    pub skin_domains: Vec<String>,
    signature_key: Option<horizon_platform::protocol::rsa::RsaPublicKey>,
}

/// A token pair from authenticate/refresh.
#[derive(Clone)]
pub(super) struct Tokens {
    pub access_token: String,
    pub client_token: String,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens(<hidden>)")
    }
}

/// A completed authenticate before choosing a profile.
pub(super) struct Login {
    pub server: Server,
    pub tokens: Tokens,
    pub profiles: Vec<ProfileInfo>,
    pub selected: Option<ProfileInfo>,
}

/// The own profile's public textures.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Textures {
    pub name: Option<String>,
    pub skin: Option<(String, String)>,
    pub cape: Option<String>,
}

/// A new random client token (a UUID-shaped string). Yggdrasil only requires that the same
/// token is sent on refresh/validate.
pub(super) fn new_client_token() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        return format!("{:032x}", now());
    }
    format!(
        "{}-{}-4{}-8{}-{}",
        hex(&bytes[0..4]),
        hex(&bytes[4..6]),
        hex(&bytes[6..8]),
        hex(&bytes[8..10]),
        hex(&bytes[10..16])
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Normalize a server address a player typed. LittleSkin's bare host is its canonical root; a
/// full URL keeps its path, loses a trailing slash, and must be HTTPS (plain HTTP is accepted
/// only for a loopback test server).
pub(super) fn normalize_server(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(LITTLESKIN_ROOT.to_owned());
    }
    if trimmed.eq_ignore_ascii_case("littleskin.cn")
        || trimmed.eq_ignore_ascii_case("https://littleskin.cn")
        || trimmed.eq_ignore_ascii_case("https://littleskin.cn/")
    {
        return Ok(LITTLESKIN_ROOT.to_owned());
    }
    let (scheme, rest) = trimmed
        .split_once("://")
        .ok_or_else(|| "Enter a LittleSkin or Yggdrasil HTTPS address.".to_string())?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err("Enter a LittleSkin or Yggdrasil HTTPS address.".into());
    }
    if rest.is_empty()
        || rest
            .chars()
            .any(|c| matches!(c, '?' | '#' | '@') || c.is_whitespace())
    {
        return Err("That is not a valid LittleSkin or Yggdrasil address.".into());
    }
    let host = rest.split('/').next().unwrap_or_default();
    if host.is_empty() {
        return Err("That is not a valid LittleSkin or Yggdrasil address.".into());
    }
    if scheme == "http" && !loopback_host(host) {
        return Err("The LittleSkin or Yggdrasil address must use HTTPS.".into());
    }
    Ok(format!("{scheme}://{}", rest.trim_end_matches('/')))
}

fn host_of(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let host = rest.split('/').next()?;
    Some(host.rsplit_once(':').map_or(host, |(h, _)| h))
}

fn loopback_host(host: &str) -> bool {
    let host = host.rsplit_once(':').map_or(host, |(h, _)| h);
    let host = host.trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost")
        || host == "127.0.0.1"
        || host == "::1"
        || host == "0.0.0.0"
}

fn host_allowed(url: &str, domains: &[String]) -> bool {
    let Some((scheme, _)) = url.split_once("://") else {
        return false;
    };
    if scheme != "https" {
        return false;
    }
    let Some(host) = host_of(url) else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    domains.iter().any(|domain| {
        let domain = domain.trim().to_ascii_lowercase();
        if let Some(suffix) = domain.strip_prefix('.') {
            host.len() > suffix.len()
                && host.ends_with(suffix)
                && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
        } else {
            host == domain
        }
    })
}

/// Read the API root's metadata.
pub(super) fn server(input: &str) -> Result<Server, String> {
    let root = normalize_server(input)?;
    let (status, v) = send(request_to("GET", &root), None, "the LittleSkin service")?;
    if status != 200 {
        return Err("Could not read the LittleSkin server's information.".into());
    }
    let skin_domains = v
        .get("skinDomains")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let signature_key = v
        .get("signaturePublickey")
        .and_then(Value::as_str)
        .and_then(parse_public_key);
    Ok(Server {
        root,
        skin_domains,
        signature_key,
    })
}

fn parse_public_key(pem: &str) -> Option<horizon_platform::protocol::rsa::RsaPublicKey> {
    let body: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .flat_map(|line| line.chars().filter(|c| !c.is_whitespace()))
        .collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(body)
        .ok()?;
    horizon_platform::protocol::rsa::RsaPublicKey::from_der(&der).ok()
}

fn verify_texture_property(
    value: &str,
    signature: &str,
    key: &horizon_platform::protocol::rsa::RsaPublicKey,
) -> bool {
    let Ok(sig) = base64::engine::general_purpose::STANDARD.decode(signature) else {
        return false;
    };
    key.verify(
        horizon_platform::protocol::rsa::SignatureHash::Sha1,
        value.as_bytes(),
        &sig,
    )
}

fn auth_error(status: u16, v: &Value) -> String {
    if status == 429 {
        return "Too many LittleSkin sign-in attempts. Wait a minute and try again.".into();
    }
    match v.get("error").and_then(Value::as_str) {
        Some("ForbiddenOperationException" | "IllegalArgumentException") => {
            "Wrong LittleSkin account or password, or this account needs another sign-in method."
                .into()
        }
        Some("UnsupportedOperationException") => "LittleSkin refused this sign-in method.".into(),
        _ if status >= 500 => "LittleSkin is not answering. Try again later.".into(),
        _ => "LittleSkin refused the sign-in.".into(),
    }
}

fn profiles_from(v: &Value) -> Vec<ProfileInfo> {
    let mut profiles: Vec<ProfileInfo> = v
        .get("availableProfiles")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|p| {
                    let id = p.get("id")?.as_str()?.replace('-', "").to_ascii_lowercase();
                    let name = p.get("name")?.as_str()?.to_owned();
                    Some(ProfileInfo { id, name })
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(selected) = selected_from(v) {
        if !profiles.iter().any(|p| p.id == selected.id) {
            profiles.push(selected);
        }
    }
    profiles
}

fn selected_from(v: &Value) -> Option<ProfileInfo> {
    let p = v.get("selectedProfile")?;
    Some(ProfileInfo {
        id: p.get("id")?.as_str()?.replace('-', "").to_ascii_lowercase(),
        name: p.get("name")?.as_str()?.to_owned(),
    })
}

/// `POST /authserver/authenticate`.
pub(super) fn login(
    input: &str,
    username: &str,
    password: &str,
    client_token: &str,
    progress: &dyn Fn(session::Phase),
) -> Result<Login, String> {
    progress(session::Phase::Yggdrasil);
    let server = server(input)?;
    let (status, v) = send(
        request_to("POST", &format!("{}/authserver/authenticate", server.root)),
        Some(Body::Json(json!({
            "agent": { "name": "Minecraft", "version": 1 },
            "username": username,
            "password": password,
            "clientToken": client_token,
            "requestUser": false,
        }))),
        "the LittleSkin service",
    )?;
    if status != 200 {
        return Err(auth_error(status, &v));
    }
    let (Some(access_token), Some(client_token)) =
        (str_field(&v, "accessToken"), str_field(&v, "clientToken"))
    else {
        return Err("LittleSkin did not return a usable session.".into());
    };
    let profiles = profiles_from(&v);
    if profiles.is_empty() {
        return Err(
            "This LittleSkin account has no character yet. Create one on LittleSkin, then sign in again."
                .into(),
        );
    }
    Ok(Login {
        server,
        tokens: Tokens {
            access_token,
            client_token,
        },
        selected: selected_from(&v),
        profiles,
    })
}

/// Refresh the token pair; `selected` binds the token to one of the account's profiles.
enum RefreshResult {
    Renewed(Tokens, Option<ProfileInfo>),
    Invalid,
    Unavailable(String),
}

fn refresh(
    root: &str,
    access_token: &str,
    client_token: &str,
    selected: Option<&ProfileInfo>,
    progress: &dyn Fn(session::Phase),
) -> RefreshResult {
    progress(session::Phase::Yggdrasil);
    let mut body = json!({
        "accessToken": access_token,
        "clientToken": client_token,
    });
    if let Some(profile) = selected {
        body["selectedProfile"] = json!({ "id": profile.id, "name": profile.name });
    }
    let (status, v) = match send(
        request_to("POST", &format!("{root}/authserver/refresh")),
        Some(Body::Json(body)),
        "the LittleSkin service",
    ) {
        Ok(answer) => answer,
        Err(e) => return RefreshResult::Unavailable(e),
    };
    match status {
        200 => match (str_field(&v, "accessToken"), str_field(&v, "clientToken")) {
            (Some(access), Some(client)) => RefreshResult::Renewed(
                Tokens {
                    access_token: access,
                    client_token: client,
                },
                selected_from(&v),
            ),
            _ => RefreshResult::Unavailable("LittleSkin did not return a usable session.".into()),
        },
        403 => RefreshResult::Invalid,
        status if status == 429 || status >= 500 => {
            RefreshResult::Unavailable(auth_error(status, &v))
        }
        _ => RefreshResult::Invalid,
    }
}

const REFRESH_INVALID: &str = "The LittleSkin sign-in expired. Sign in again.";

/// Pick one of the account's characters, binding the token to it with a refresh request when
/// the service did not already select it. The `selectedProfile` is an object (`id` and `name`)
/// as the Yggdrasil specification (and LittleSkin) requires; a bare UUID gets a 403.
fn select_profile(
    login: &mut Login,
    wanted: &str,
    progress: &dyn Fn(session::Phase),
) -> Result<ProfileInfo, String> {
    let text = wanted.trim();
    let id = text.replace('-', "").to_ascii_lowercase();
    let profile = login
        .profiles
        .iter()
        .find(|p| p.id == id || p.name.eq_ignore_ascii_case(text))
        .cloned()
        .ok_or_else(|| "That LittleSkin character is not on this account.".to_string())?;
    if login.selected.as_ref().is_some_and(|p| p.id == profile.id) {
        return Ok(profile);
    }
    match refresh(
        &login.server.root,
        &login.tokens.access_token,
        &login.tokens.client_token,
        Some(&profile),
        progress,
    ) {
        RefreshResult::Renewed(tokens, selected) => {
            login.tokens = tokens;
            login.selected = selected.or(Some(profile.clone()));
            Ok(profile)
        }
        RefreshResult::Invalid => Err(REFRESH_INVALID.into()),
        RefreshResult::Unavailable(e) => Err(e),
    }
}

/// Parse the own profile's `textures` property, accepting only the API root's skin domains.
fn textures_from_profile(server: &Server, v: &Value) -> Textures {
    let mut out = Textures {
        name: str_field(v, "name"),
        ..Textures::default()
    };
    let Some(property) = v
        .get("properties")
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .find(|p| p.get("name").and_then(Value::as_str) == Some("textures"))
        })
    else {
        return out;
    };
    let Some(value) = property.get("value").and_then(Value::as_str) else {
        return out;
    };
    if let Some(signature) = property.get("signature").and_then(Value::as_str) {
        let Some(key) = server.signature_key.as_ref() else {
            return out;
        };
        if !verify_texture_property(value, signature, key) {
            return out;
        }
    }
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(value) else {
        return out;
    };
    let Ok(json) = serde_json::from_slice::<Value>(&decoded) else {
        return out;
    };
    let Some(textures) = json.get("textures").and_then(Value::as_object) else {
        return out;
    };
    for (kind, texture) in textures {
        let Some(url) = texture.get("url").and_then(Value::as_str) else {
            continue;
        };
        if !host_allowed(url, &server.skin_domains) {
            continue;
        }
        match kind.as_str() {
            "SKIN" => {
                let slim = texture
                    .get("metadata")
                    .and_then(|m| m.get("model"))
                    .and_then(Value::as_str)
                    == Some("slim");
                out.skin = Some((url.to_owned(), if slim { "slim" } else { "classic" }.into()));
            }
            "CAPE" => out.cape = Some(url.to_owned()),
            _ => {}
        }
    }
    out
}

/// `GET /sessionserver/session/minecraft/profile/{uuid}`.
pub(super) fn profile(server: &Server, id: &str) -> Option<Textures> {
    let url = format!(
        "{}/sessionserver/session/minecraft/profile/{}",
        server.root, id
    );
    let (status, v) = send(request_to("GET", &url), None, "the LittleSkin service").ok()?;
    if status != 200 {
        return None;
    }
    Some(textures_from_profile(server, &v))
}

/// Finish a sign-in: choose `choice` (else the server's selected profile, else the only one),
/// fetch the profile, and save the account and its secrets.
pub(super) fn finish_login(
    mut login: Login,
    choice: Option<&str>,
    expected: Option<&Account>,
    store: &dyn SecretStore,
    accounts_path: &Path,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(session::Phase),
) -> Result<Account, String> {
    if cancelled() {
        return Err("Sign-in cancelled.".into());
    }
    let chosen = match choice {
        Some(id) => Some(id.to_owned()),
        None => login
            .selected
            .as_ref()
            .map(|p| p.id.clone())
            .or_else(|| (login.profiles.len() == 1).then(|| login.profiles[0].id.clone())),
    }
    .ok_or_else(|| "Choose a LittleSkin character.".to_string())?;
    let selected = select_profile(&mut login, &chosen, progress)?;
    if cancelled() {
        return Err("Sign-in cancelled.".into());
    }
    progress(session::Phase::Profile);
    let textures = profile(&login.server, &selected.id).unwrap_or_default();
    if let Some(expected) = expected {
        if expected.uuid != selected.id {
            return Err(format!(
                "Signed in as {} instead of {}. Use the LittleSkin character for {} and try again.",
                textures.name.as_deref().unwrap_or(&selected.name),
                expected.name,
                expected.name
            ));
        }
    }
    let account = Account {
        uuid: selected.id.clone(),
        name: textures
            .name
            .clone()
            .unwrap_or_else(|| selected.name.clone()),
        skin: textures.skin,
        cape: textures.cape,
        provider: Provider::Yggdrasil,
        auth_server: Some(login.server.root.clone()),
        skin_domains: login.server.skin_domains,
    };
    let secrets = YggdrasilSecrets::new(
        login.tokens.access_token,
        login.tokens.client_token,
        login.server.root.clone(),
    );
    let _operation = session::lock(store)?;
    if cancelled() {
        return Err("Sign-in cancelled.".into());
    }
    let mut accounts = Accounts::load_from(accounts_path);
    if let Some(expected) = expected {
        if accounts.find(&expected.uuid).is_none() {
            return Err(
                "That account was signed out while sign-in was in progress. Add it again to continue."
                    .into(),
            );
        }
    }
    let selected_before = accounts.selected.clone();
    progress(session::Phase::Saving);
    accounts.keep_yggdrasil(store, account.clone(), &secrets)?;
    if expected.is_some() {
        accounts.selected = selected_before;
    }
    accounts.save_to(accounts_path)?;
    Ok(account)
}

/// `POST /authserver/validate` (none when the service can't be reached). `Ok(None)` means the
/// service answered, but not with a recognizable validation answer.
fn validate(root: &str, secrets: &YggdrasilSecrets) -> Result<bool, String> {
    let (status, _v) = send(
        request_to("POST", &format!("{root}/authserver/validate")),
        Some(Body::Json(json!({
            "accessToken": secrets.access_token,
            "clientToken": secrets.client_token,
        }))),
        "the LittleSkin service",
    )?;
    match status {
        200 | 204 => Ok(true),
        400 | 401 | 403 => Ok(false),
        429 | 500..=599 => Err("LittleSkin is not answering. Try again later.".into()),
        _ => Ok(false),
    }
}

/// Refresh `account` (or just validate it, unless `renew`). Used by Play, the window's Refresh
/// and the CLI/MCP. A transient failure keeps the saved token and marks Retry; a refusal marks
/// the account Sign in required and keeps that state.
pub(super) fn refresh_account_tracked(
    store: &dyn SecretStore,
    account: &Account,
    accounts_path: &Path,
    renew: bool,
    progress: &dyn Fn(session::Phase),
) -> session::Refreshed {
    let mut profile_changed = false;
    let result = (|| -> Result<session::Status, String> {
        progress(session::Phase::Queued);
        let _operation = session::lock(store)?;
        progress(session::Phase::Keychain);
        let Some(mut secrets) = read_yggdrasil(store, account)? else {
            return Ok(session::Status::from_yggdrasil(None));
        };
        if secrets.sign_in_required {
            return Ok(session::Status::from_yggdrasil(Some(&secrets)));
        }
        let Some(root) = account.auth_server.clone() else {
            return Ok(session::Status::from_yggdrasil(None));
        };
        let before = serde_json::to_string(&secrets).ok();
        let valid = if renew {
            false
        } else {
            match validate(&root, &secrets) {
                Ok(valid) => valid,
                Err(e) => {
                    let mut status = session::Status::from_yggdrasil(Some(&secrets));
                    status.state = session::State::Retry;
                    status.message = e;
                    return Ok(status);
                }
            }
        };
        if !valid {
            progress(session::Phase::Yggdrasil);
            match refresh(
                &root,
                &secrets.access_token,
                &secrets.client_token,
                None,
                progress,
            ) {
                RefreshResult::Renewed(tokens, _) => {
                    secrets = YggdrasilSecrets::new(
                        tokens.access_token,
                        tokens.client_token,
                        root.clone(),
                    );
                }
                RefreshResult::Invalid => {
                    secrets.sign_in_required = true;
                    let after = serde_json::to_string(&secrets).ok();
                    if after != before {
                        progress(session::Phase::Saving);
                        store.set(&yggdrasil_key(&account.uuid), &after.unwrap_or_default())?;
                    }
                    return Ok(session::Status::from_yggdrasil(Some(&secrets)));
                }
                RefreshResult::Unavailable(e) => {
                    let mut status = session::Status::from_yggdrasil(Some(&secrets));
                    status.state = session::State::Retry;
                    status.message = e;
                    return Ok(status);
                }
            }
        }
        // The token is good. Keep it, and refresh the public profile (name/skin) best-effort.
        if let Ok(server) = server(&root) {
            if let Some(textures) = profile(&server, &account.uuid) {
                let mut saved = Accounts::load_from(accounts_path);
                if let Some(known) = saved.accounts.iter_mut().find(|a| a.uuid == account.uuid) {
                    let mut changed = false;
                    if let Some(name) = textures.name {
                        if known.name != name {
                            known.name = name;
                            changed = true;
                        }
                    }
                    if known.skin != textures.skin {
                        known.skin = textures.skin;
                        changed = true;
                    }
                    if known.cape != textures.cape {
                        known.cape = textures.cape;
                        changed = true;
                    }
                    if known.skin_domains != server.skin_domains {
                        known.skin_domains = server.skin_domains;
                        changed = true;
                    }
                    if changed {
                        profile_changed = true;
                        progress(session::Phase::Saving);
                        let _ = saved.save_to(accounts_path);
                    }
                }
            }
        }
        let after = serde_json::to_string(&secrets).ok();
        if after != before {
            progress(session::Phase::Saving);
            if let Some(text) = after {
                store.set(&yggdrasil_key(&account.uuid), &text)?;
            }
        }
        Ok(session::Status::from_yggdrasil(Some(&secrets)))
    })();
    session::Refreshed {
        status: result.unwrap_or_else(|e| session::Status::failed(&e)),
        profile_changed,
    }
}

/// Best-effort revoke on sign-out: local removal must always succeed.
pub(super) fn invalidate_best_effort(account: &Account, secrets: &YggdrasilSecrets) {
    let Some(root) = account.auth_server.as_deref() else {
        return;
    };
    if secrets.access_token.is_empty() {
        return;
    }
    let _ = send(
        request_to("POST", &format!("{root}/authserver/invalidate")),
        Some(Body::Json(json!({
            "accessToken": secrets.access_token,
            "clientToken": secrets.client_token,
        }))),
        "the LittleSkin service",
    );
}
