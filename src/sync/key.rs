//! The vault key: 32 random bytes in the login Keychain (never in the ozen folder), and what the
//! relay (ozenhq/sync src/auth) and the encryption derive from it.
use data_encoding::HEXLOWER;
use hkdf::Hkdf;
#[cfg(all(test, target_os = "macos"))]
use security_framework::os::macos::keychain::SecKeychain;
#[cfg(all(not(test), target_os = "macos"))]
use security_framework::passwords::{get_generic_password, set_generic_password};
use sha2::{Digest, Sha256};

/// The vault key is a generic password in the login Keychain: a file-based keychain, which iCloud
/// Keychain never syncs and where a synchronizable item can't exist at all (asking for one is errSecParam,
/// key_tests). That keeps the one secret that reads the synced meetings off Apple's servers (OFE-64), so key
/// storage must never move to the data protection keychain or ask for a synced item (guarded in
/// key_tests). Its accessibility is the login Keychain's: unlocked while the user is logged in, so a
/// background `ozen sync run` reads it with the screen locked.
pub(super) const SERVICE: &str = "ozen-sync";
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // the Keychain is macOS only
const ACCOUNT: &str = "vault-key";

/// A 32-byte key: the vault key or one derived from it. Wiped from memory when dropped, and not `Copy`,
/// so it isn't silently duplicated (OFE-60); clone it only where a second owner is needed.
pub type Key = zeroize::Zeroizing<[u8; 32]>;

/// `bytes` as a key.
pub fn key(bytes: [u8; 32]) -> Key {
    zeroize::Zeroizing::new(bytes)
}

fn hkdf(key: &Key, info: &str) -> Key {
    let mut out = self::key([0; 32]);
    Hkdf::<Sha256>::new(None, &key[..])
        .expand(info.as_bytes(), &mut out[..])
        .expect("32 bytes is a valid HKDF-SHA256 length");
    out
}

/// The bearer token the relay checks: an HKDF output separate from the encryption key.
pub fn token(key: &Key) -> zeroize::Zeroizing<String> {
    // HEXLOWER allocates the exact length once: no reallocation leaves key hex behind.
    zeroize::Zeroizing::new(HEXLOWER.encode(&hkdf(key, "ozen-sync token")[..]))
}

/// The vault's name on the relay: hex(SHA-256(token)), 64 lowercase hex chars. The relay checks a
/// Mac's token by hashing it, so it stores nothing (ozenhq/sync OFE-26).
pub fn vault_id(key: &Key) -> String {
    HEXLOWER.encode(&Sha256::digest(token(key).as_bytes()))
}

/// The vault id as shown to people: its first 8 hex chars, enough to tell vaults apart. The full id is
/// what the relay sees for one user's Macs, so it never goes to output, logs or screenshots (OFE-80).
pub fn short(vault_id: &str) -> &str {
    vault_id
        .char_indices()
        .nth(8)
        .map_or(vault_id, |(i, _)| &vault_id[..i])
}

/// The key ops are sealed with; never sent anywhere.
pub fn seal_key(key: &Key) -> Key {
    hkdf(key, "ozen-sync seal")
}

/// The key two Macs on one network prove they share before syncing directly (local.rs). The relay
/// knows the token, so the LAN proof must not be derivable from it; this is a separate HKDF output.
pub fn lan_key(key: &Key) -> Key {
    hkdf(key, "ozen-sync lan")
}

/// The ozen-folder file naming the vault this Mac is in, by its short id (public: `short`). With it, a
/// key missing from the Keychain reads as lost, not as a first run (OFE-77).
pub const VAULT: &str = ".sync-vault";

/// The short id in `VAULT`, if this Mac was in a vault.
pub fn remembered() -> Option<String> {
    std::fs::read_to_string(VAULT)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Notes in `VAULT` that this Mac is in `k`'s vault.
pub fn remember(k: &Key) -> Result<(), String> {
    std::fs::write(VAULT, short(&vault_id(k))).map_err(|e| format!("{VAULT}: {e}"))
}

/// What to do when this Mac was in vault `v` but its key is gone from the Keychain.
fn lost(v: &str) -> String {
    format!(
        "this Mac was in vault {v}, but its key is gone from the Keychain; a new key would leave \
that vault. Run `ozen sync pair` on another Mac in it, then `ozen sync join` here. To start a new \
vault instead, run `ozen sync off`, then `ozen sync init`"
    )
}

/// Why there's no key here: lost (`lost`) if this Mac was in a vault, else `first`, the first-run hint.
pub fn missing(first: &str) -> String {
    remembered().map_or_else(|| first.to_string(), |v| lost(&v))
}

/// The stored key, or a new random one saved through `write`. Running it again keeps the key. If none
/// is stored but this Mac was in vault `remembered`, the key was lost (a Keychain reset, a migration):
/// a new one would silently leave that vault, so it errors with how to get the key back instead.
pub fn load_or_create(
    remembered: Option<&str>,
    read: impl FnOnce() -> Result<Option<Vec<u8>>, String>,
    write: impl FnOnce(&Key) -> Result<(), String>,
) -> Result<Key, String> {
    if let Some(k) = read()? {
        return from_bytes(k);
    }
    if let Some(v) = remembered {
        return Err(lost(v));
    }
    let k = random()?;
    write(&k)?;
    Ok(k)
}

/// A new random key.
pub fn random() -> Result<Key, String> {
    let mut k = key([0; 32]);
    getrandom::fill(&mut k[..]).map_err(|e| format!("random key: {e}"))?;
    Ok(k)
}

/// Stored bytes as a key; the bytes are wiped either way.
fn from_bytes(bytes: Vec<u8>) -> Result<Key, String> {
    let bytes = zeroize::Zeroizing::new(bytes);
    if bytes.len() != 32 {
        return Err("vault key in the Keychain is not 32 bytes".into());
    }
    let mut k = key([0; 32]);
    k.copy_from_slice(&bytes);
    Ok(k)
}

/// The vault key, from the login Keychain. Debug builds only: `OZEN_SYNC_KEY_FILE` names a file with a
/// throwaway key instead (scripts/sync-dev.sh), so dev sandboxes never touch the Keychain or join the
/// vault of the user's real Macs.
fn read() -> Result<Option<Vec<u8>>, String> {
    if let Some(f) = key_file() {
        return std::fs::read(&f)
            .map(Some)
            .map_err(|e| format!("OZEN_SYNC_KEY_FILE {}: {e}", f.to_string_lossy()));
    }
    read_at(SERVICE)
}

/// The throwaway key file a debug build uses instead of the Keychain (`read`), for reading, storing and
/// forgetting alike: a dev sandbox must never write the user's real key.
fn key_file() -> Option<std::ffi::OsString> {
    std::env::var_os("OZEN_SYNC_KEY_FILE").filter(|_| cfg!(debug_assertions))
}

/// Tests' keychain: a throwaway file named by `OZEN_TEST_KEYCHAIN` (key_tests::throwaway), never the
/// login Keychain, with prompts off for the whole process, so a test can neither change the user's keys nor
/// show a dialog that blocks every Keychain call on the Mac (OFE-55). Without one, tests fail.
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn test_keychain() -> Result<SecKeychain, String> {
    static NO_PROMPTS: std::sync::Once = std::sync::Once::new();
    NO_PROMPTS.call_once(|| {
        if let Ok(l) = SecKeychain::disable_user_interaction() {
            std::mem::forget(l); // for the rest of the process
        }
    });
    let p = std::env::var_os("OZEN_TEST_KEYCHAIN")
        .ok_or("tests never use the login Keychain: make a key_tests::throwaway() first")?;
    let mut k = SecKeychain::open(p).map_err(|e| format!("test keychain: {e}"))?;
    k.unlock(Some(TEST_PASSWORD))
        .map_err(|e| format!("test keychain: {e}"))?;
    Ok(k)
}

#[cfg(all(test, target_os = "macos"))]
pub(crate) const TEST_PASSWORD: &str = "ozen-test";

/// Off macOS there is no Keychain, so no key can be kept: sync says so instead of keeping it in a file.
#[cfg(not(target_os = "macos"))]
const NO_KEYCHAIN: crate::error::Unsupported =
    crate::error::Unsupported("keeping sync keys (it uses the Keychain)");

/// The raw item under Keychain service `service` (tests use a throwaway one).
#[cfg(target_os = "macos")]
fn read_at(service: &str) -> Result<Option<Vec<u8>>, String> {
    #[cfg(test)]
    let found = test_keychain()?
        .find_generic_password(service, ACCOUNT)
        .map(|(p, _)| p.to_vec());
    #[cfg(not(test))]
    let found = get_generic_password(service, ACCOUNT);
    match found {
        Ok(k) => Ok(Some(k)),
        Err(e) if e.code() == -25300 => Ok(None), // errSecItemNotFound
        Err(e) => Err(format!("Keychain: {e}")),
    }
}

#[cfg(not(target_os = "macos"))]
fn read_at(_service: &str) -> Result<Option<Vec<u8>>, String> {
    Err(NO_KEYCHAIN.into())
}

/// A stored key's bytes as a key.
fn typed(k: Option<Vec<u8>>) -> Result<Option<Key>, String> {
    k.map(from_bytes).transpose()
}

/// The key in the login Keychain if `ozen sync init` or `join` stored one; never makes one.
pub fn stored() -> Result<Option<Key>, String> {
    typed(read()?)
}

/// `stored`, under Keychain service `service`.
#[cfg(test)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn stored_at(service: &str) -> Result<Option<Key>, String> {
    typed(read_at(service)?)
}

/// Saves `k` as the key in the login Keychain, replacing any other.
pub fn store(k: &Key) -> Result<(), String> {
    match key_file() {
        Some(f) => std::fs::write(&f, &k[..]).map_err(|e| format!("OZEN_SYNC_KEY_FILE: {e}")),
        None => store_at(SERVICE, k),
    }
}

/// `store`, under Keychain service `service`.
#[cfg(target_os = "macos")]
pub fn store_at(service: &str, k: &Key) -> Result<(), String> {
    #[cfg(test)]
    let r = test_keychain()?.set_generic_password(service, ACCOUNT, &k[..]);
    #[cfg(not(test))]
    let r = set_generic_password(service, ACCOUNT, &k[..]);
    r.map_err(|e| format!("Keychain: {e}"))
}

/// `store`, under Keychain service `service`: off macOS there is no Keychain.
#[cfg(not(target_os = "macos"))]
pub fn store_at(_service: &str, _k: &Key) -> Result<(), String> {
    Err(NO_KEYCHAIN.into())
}

/// Removes the key from the login Keychain (`ozen sync off`); fine if there was none.
pub fn forget() -> Result<(), String> {
    match key_file() {
        Some(f) => match std::fs::remove_file(&f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("OZEN_SYNC_KEY_FILE: {e}"))
            }
            _ => Ok(()),
        },
        None => forget_at(SERVICE),
    }
}

/// `forget`, under Keychain service `service`.
#[cfg(target_os = "macos")]
pub fn forget_at(service: &str) -> Result<(), String> {
    #[cfg(test)]
    let r = test_keychain()?
        .find_generic_password(service, ACCOUNT)
        .map(|(_, item)| item.delete());
    #[cfg(not(test))]
    let r = security_framework::passwords::delete_generic_password(service, ACCOUNT);
    match r {
        Err(e) if e.code() != -25300 => Err(format!("Keychain: {e}")), // -25300: errSecItemNotFound
        _ => Ok(()),
    }
}

/// `forget`, under Keychain service `service`: off macOS there is no Keychain.
#[cfg(not(target_os = "macos"))]
pub fn forget_at(_service: &str) -> Result<(), String> {
    Err(NO_KEYCHAIN.into())
}

/// The key in the login Keychain, made on first use, unless this Mac was in vault `remembered`.
pub fn keychain(remembered: Option<&str>) -> Result<Key, String> {
    load_or_create(remembered, read, store)
}

#[cfg(test)]
#[path = "key_tests.rs"]
pub(super) mod tests;
