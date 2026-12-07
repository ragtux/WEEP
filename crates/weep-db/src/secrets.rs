//! A connection's password: never in a connection file, kept in the system's
//! keyring, and asked for each time where there is none (the owner's
//! decision, `docs/roadmap.md`, the databases pack, step 1).
//!
//! The keyring itself is the app's to reach (gpui's credentials: the Secret
//! Service, Keychain Services, the Credential Manager). Here is what does not
//! need it: the name a password is kept under, and the two decisions around a
//! connect as plain functions.

use crate::connections::{Auth, ServerTarget};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The name a connection's password is kept under in the keyring, from the
/// connection's key (its id): a rename keeps the password, a removed
/// connection's is deleted by this name.
pub fn keyring_url(key: &str) -> String {
    format!("weep://connection/{key}")
}

/// Whose password a keyring entry is: the user at the server, kept beside
/// the password as the entry's user name. The keyring's name is the
/// connection's key alone, and another workspace's file may use the same
/// key for another server: a password is only ever sent where it was
/// taken, so an entry of another account counts as none
/// ([`found_in_keyring`]).
pub fn keyring_account(server: &ServerTarget) -> String {
    let user = server.user.as_deref().unwrap_or_default();
    let mut account = format!("{user}@{}:{}", server.host, server.port);
    if let Some(ssh) = &server.ssh {
        account.push_str(" via ");
        account.push_str(&ssh.host);
    }
    account
}

/// What a read of the keyring means for a connection of `account`: `entry`
/// is the user name and the password it holds under the connection's name.
pub fn found_in_keyring(entry: Option<(String, String)>, account: &str) -> Keyring {
    match entry {
        Some((kept_for, password)) if kept_for == account => Keyring::Found(password),
        // Another server's or another user's: asked for, and a typed one
        // takes its place.
        Some(_) | None => Keyring::Empty,
    }
}

/// `savePassword` in the per-user file: how long a typed password is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SavePassword {
    /// In the keyring; where there is none it falls back to `Never`.
    #[default]
    Forever,
    /// In memory until WEEP quits.
    UntilRestart,
    /// Nowhere: asked for at every connect.
    Never,
}

impl SavePassword {
    pub fn is_default(&self) -> bool {
        *self == SavePassword::default()
    }
}

/// What the keyring answered for a connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keyring {
    /// It holds this password.
    Found(String),
    /// It works and holds none.
    Empty,
    /// There is none on this machine, or it refused (locked, no session bus).
    Unavailable,
}

/// What to do before connecting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Connect, with this password if any.
    Connect(Option<String>),
    /// Ask the user. `can_save` is false where a typed password could not be
    /// kept past this connect, so the prompt offers nothing it cannot do.
    Ask { can_save: bool },
}

/// The step before a connect. `remembered` is the password typed earlier in
/// this run, if one is held in memory; `keyring` is not consulted (pass
/// `Unavailable`) by a caller that already knows `save` is not `Forever`.
/// A password that the server then refuses is the caller's to forget
/// ([`Memory::forget`], the keyring's delete) before asking again.
pub fn before_connect(
    auth: Auth,
    save: SavePassword,
    remembered: Option<&str>,
    keyring: &Keyring,
) -> Step {
    if auth != Auth::Password {
        // No auth and pgpass send no password of WEEP's.
        return Step::Connect(None);
    }
    if let Some(password) = remembered {
        return Step::Connect(Some(password.to_string()));
    }
    match (save, keyring) {
        (SavePassword::Forever, Keyring::Found(password)) => Step::Connect(Some(password.clone())),
        (SavePassword::Forever, Keyring::Empty) | (SavePassword::UntilRestart, _) => {
            Step::Ask { can_save: true }
        }
        (SavePassword::Forever, Keyring::Unavailable) | (SavePassword::Never, _) => {
            Step::Ask { can_save: false }
        }
    }
}

/// Where a password the user typed goes once the server took it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Keyring,
    Memory,
    Nowhere,
}

/// Where a typed password is kept. With no keyring, `Forever` keeps nothing:
/// it is asked for each time, never written anywhere else.
pub fn after_connect(save: SavePassword, keyring_available: bool) -> Keep {
    match save {
        SavePassword::Forever if keyring_available => Keep::Keyring,
        SavePassword::Forever | SavePassword::Never => Keep::Nowhere,
        SavePassword::UntilRestart => Keep::Memory,
    }
}

/// Whether the keyring's entry of a connection is to be deleted after its
/// files were read again: it kept its password there (`was`) and is gone
/// from the file (`now` is `None`) or no longer keeps one there. The user's
/// way to have a password forgotten is `savePassword` set to another word.
pub fn forgets(was: (Auth, SavePassword), now: Option<(Auth, SavePassword)>) -> bool {
    let kept = |(auth, save): (Auth, SavePassword)| {
        auth == Auth::Password && save == SavePassword::Forever
    };
    kept(was) && !now.is_some_and(kept)
}

/// The passwords held until WEEP quits, by connection key. Its `Debug` prints
/// no password.
#[derive(Default)]
pub struct Memory {
    passwords: HashMap<String, String>,
}

impl Memory {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.passwords.get(key).map(String::as_str)
    }

    pub fn remember(&mut self, key: &str, password: &str) {
        self.passwords.insert(key.to_string(), password.to_string());
    }

    pub fn forget(&mut self, key: &str) {
        self.passwords.remove(key);
    }
}

impl std::fmt::Debug for Memory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Memory({} passwords)", self.passwords.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_in_the_keyring_connects_without_asking() {
        let found = Keyring::Found("pw".to_string());
        assert_eq!(
            before_connect(Auth::Password, SavePassword::Forever, None, &found),
            Step::Connect(Some("pw".to_string()))
        );
    }

    #[test]
    fn an_empty_keyring_asks_and_can_save() {
        assert_eq!(
            before_connect(Auth::Password, SavePassword::Forever, None, &Keyring::Empty),
            Step::Ask { can_save: true }
        );
    }

    #[test]
    fn with_no_keyring_it_is_asked_each_time_and_kept_nowhere() {
        assert_eq!(
            before_connect(
                Auth::Password,
                SavePassword::Forever,
                None,
                &Keyring::Unavailable
            ),
            Step::Ask { can_save: false }
        );
        assert_eq!(after_connect(SavePassword::Forever, false), Keep::Nowhere);
        assert_eq!(after_connect(SavePassword::Forever, true), Keep::Keyring);
    }

    #[test]
    fn never_ignores_what_the_keyring_holds() {
        let found = Keyring::Found("old".to_string());
        assert_eq!(
            before_connect(Auth::Password, SavePassword::Never, None, &found),
            Step::Ask { can_save: false }
        );
        assert_eq!(after_connect(SavePassword::Never, true), Keep::Nowhere);
    }

    #[test]
    fn until_restart_asks_once_a_run() {
        let mut memory = Memory::default();
        assert_eq!(
            before_connect(
                Auth::Password,
                SavePassword::UntilRestart,
                memory.get("a"),
                &Keyring::Unavailable
            ),
            Step::Ask { can_save: true }
        );
        assert_eq!(
            after_connect(SavePassword::UntilRestart, true),
            Keep::Memory
        );
        memory.remember("a", "pw");
        assert_eq!(
            before_connect(
                Auth::Password,
                SavePassword::UntilRestart,
                memory.get("a"),
                &Keyring::Unavailable
            ),
            Step::Connect(Some("pw".to_string()))
        );
        memory.forget("a");
        assert_eq!(memory.get("a"), None);
    }

    #[test]
    fn other_ways_in_send_no_password() {
        let found = Keyring::Found("pw".to_string());
        for auth in [Auth::None, Auth::Pgpass] {
            assert_eq!(
                before_connect(auth, SavePassword::Forever, Some("typed"), &found),
                Step::Connect(None)
            );
        }
    }

    #[test]
    fn a_password_kept_forever_is_forgotten_with_its_connection_or_its_choice() {
        use SavePassword::*;
        let kept = (Auth::Password, Forever);
        // Gone from the file.
        assert!(forgets(kept, None));
        // No longer kept in the keyring, or no password at all.
        assert!(forgets(kept, Some((Auth::Password, Never))));
        assert!(forgets(kept, Some((Auth::Password, UntilRestart))));
        assert!(forgets(kept, Some((Auth::Pgpass, Forever))));
        // Unchanged: it stays.
        assert!(!forgets(kept, Some(kept)));
        // The keyring never held one: it is not touched.
        assert!(!forgets((Auth::Password, Never), None));
        assert!(!forgets((Auth::Password, UntilRestart), Some(kept)));
        assert!(!forgets((Auth::None, Forever), None));
    }

    #[test]
    fn a_password_goes_only_to_the_account_it_was_taken_from() {
        let server = |user: &str, host: &str, port| ServerTarget {
            host: host.to_string(),
            port,
            user: Some(user.to_string()),
            ..ServerTarget::default()
        };
        let ours = keyring_account(&server("ann", "db.example", 5432));
        assert_eq!(ours, "ann@db.example:5432");
        let entry = |account: &str| Some((account.to_string(), "pw".to_string()));
        assert_eq!(
            found_in_keyring(entry(&ours), &ours),
            Keyring::Found("pw".to_string())
        );
        // The same key in another workspace's file, naming another host,
        // port or user: nothing is sent, the keyring still works.
        for other in [
            server("ann", "evil.example", 5432),
            server("ann", "db.example", 6543),
            server("bob", "db.example", 5432),
        ] {
            assert_eq!(
                found_in_keyring(entry(&ours), &keyring_account(&other)),
                Keyring::Empty
            );
        }
        assert_eq!(found_in_keyring(None, &ours), Keyring::Empty);
        // A tunnel's host is part of where the server is.
        let mut tunnelled = server("ann", "localhost", 5432);
        tunnelled.ssh = Some(crate::connections::Ssh {
            host: "bastion".to_string(),
            ..Default::default()
        });
        assert_eq!(
            keyring_account(&tunnelled),
            "ann@localhost:5432 via bastion"
        );
    }

    #[test]
    fn memory_prints_no_password() {
        let mut memory = Memory::default();
        memory.remember("a", "hunter2");
        assert!(!format!("{memory:?}").contains("hunter2"));
    }

    #[test]
    fn the_keyring_name_is_the_connections_key() {
        assert_eq!(keyring_url("6f0c"), "weep://connection/6f0c");
    }
}
