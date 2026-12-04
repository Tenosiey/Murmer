//! Persistent user name to public key bindings.
//!
//! The first verified public key that authenticates under a name claims that
//! name permanently. Presence handling rejects any later connection that
//! claims the name with a different key (or none), so an offline user's name
//! — and the role attached to it — cannot be taken over. A binding can be
//! released by the operator with the `unbind-name` CLI subcommand, e.g. when
//! a user lost their keypair.
//!
//! The row also holds the user's post-quantum key bundle (`pq_keys`), stored
//! as the JSON the client signed; presence handling verifies it against the
//! bound key before it gets here. Empty means the client never sent one.
//!
//! The binding row also carries the user's avatar: a `/files/<key>` URL
//! pointing at a validated upload, or an empty string when unset.

use rusqlite::{OptionalExtension, params};

use super::{Db, DbCall, DbError};

/// Look up the public key a user name is bound to, if any.
pub async fn get_user_key(db: &Db, user_name: &str) -> Result<Option<String>, DbError> {
    let user_name = user_name.to_owned();
    db.call_db(move |conn| {
        let key = conn
            .prepare_cached("SELECT public_key FROM user_keys WHERE user_name = ?1")?
            .query_row(params![user_name], |row| row.get(0))
            .ok();
        Ok(key)
    })
    .await
}

/// Look up the account name a public key is bound to, if any.
///
/// The reverse of [`get_user_key`]. A key with no binding has never
/// successfully authenticated with this server.
pub async fn user_for_key(db: &Db, public_key: &str) -> Result<Option<String>, DbError> {
    let public_key = public_key.to_owned();
    db.call_db(move |conn| {
        let user = conn
            .prepare_cached("SELECT user_name FROM user_keys WHERE public_key = ?1 LIMIT 1")?
            .query_row(params![public_key], |row| row.get(0))
            .ok();
        Ok(user)
    })
    .await
}

/// Bind a user name to a public key. An existing binding is left untouched:
/// first key wins, later claims must match it. Returns `true` when the
/// binding was newly created, i.e. this is the user's first connection —
/// presence handling uses that to deliver the one-time welcome message.
pub async fn bind_user_key(db: &Db, user_name: &str, public_key: &str) -> Result<bool, DbError> {
    let user_name = user_name.to_owned();
    let public_key = public_key.to_owned();
    db.call_db(move |conn| {
        let inserted = conn.execute(
            "INSERT OR IGNORE INTO user_keys (user_name, public_key) VALUES (?1, ?2)",
            params![user_name, public_key],
        )?;
        Ok(inserted > 0)
    })
    .await
}

/// Bind a user's verified post-quantum key bundle, unless one is already
/// bound: first bundle wins, exactly as the first identity key does. Once
/// bound, its ML-DSA key gates every login, so a later bundle signed by a
/// broken Ed25519 key must not be able to replace it. An honest client
/// derives the same keys from its seed every time and never needs to.
pub async fn set_user_pq_keys(db: &Db, user_name: &str, bundle: &str) -> Result<(), DbError> {
    let user_name = user_name.to_owned();
    let bundle = bundle.to_owned();
    db.call_db(move |conn| {
        conn.prepare_cached(
            "UPDATE user_keys SET pq_keys = ?2 WHERE user_name = ?1 AND pq_keys = ''",
        )?
        .execute(params![user_name, bundle])?;
        Ok(())
    })
    .await
}

/// The post-quantum key bundle a user published, if any.
pub async fn get_user_pq_keys(db: &Db, user_name: &str) -> Result<Option<String>, DbError> {
    let user_name = user_name.to_owned();
    db.call_db(move |conn| {
        let bundle: Option<String> = conn
            .prepare_cached("SELECT pq_keys FROM user_keys WHERE user_name = ?1")?
            .query_row(params![user_name], |row| row.get(0))
            .optional()?;
        Ok(bundle.filter(|b| !b.is_empty()))
    })
    .await
}

/// Set (or clear, with an empty string) a user's avatar URL. Returns `true`
/// if the user has a binding row; users without one (e.g. bots) cannot carry
/// an avatar.
pub async fn set_user_avatar(db: &Db, user_name: &str, avatar: &str) -> Result<bool, DbError> {
    let user_name = user_name.to_owned();
    let avatar = avatar.to_owned();
    db.call_db(move |conn| {
        let updated = conn.execute(
            "UPDATE user_keys SET avatar = ?2 WHERE user_name = ?1",
            params![user_name, avatar],
        )?;
        Ok(updated > 0)
    })
    .await
}

/// Look up a user's avatar URL. `None` when unset or the user is unknown.
pub async fn get_user_avatar(db: &Db, user_name: &str) -> Result<Option<String>, DbError> {
    let user_name = user_name.to_owned();
    db.call_db(move |conn| {
        let avatar: Option<String> = conn
            .query_row(
                "SELECT avatar FROM user_keys WHERE user_name = ?1",
                params![user_name],
                |row| row.get(0),
            )
            .ok();
        Ok(avatar.filter(|a| !a.is_empty()))
    })
    .await
}

/// All users with a configured avatar, for the snapshot sent to new clients.
pub async fn get_all_avatars(db: &Db) -> Result<Vec<(String, String)>, DbError> {
    db.call_db(|conn| {
        let mut stmt =
            conn.prepare_cached("SELECT user_name, avatar FROM user_keys WHERE avatar <> ''")?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
    .await
}

/// A user's profile as stored on their name/key binding. `display_name`,
/// `nickname` and `about` are empty when unset; `created_at` is when the name
/// was first claimed and doubles as "member since".
///
/// The nickname is the server's label for the user and wins over the
/// display name in the UI, because a moderator may have set it.
#[derive(Clone, Debug)]
pub struct UserProfile {
    pub user_name: String,
    pub display_name: String,
    pub nickname: String,
    pub about: String,
    /// Custom status line, empty when unset.
    pub status_text: String,
    /// When the status line lapses, in Unix milliseconds; 0 is never. Kept
    /// as stored rather than cleared by a timer: readers drop a lapsed line,
    /// see [`UserProfile::active_status`].
    pub status_expires_at: i64,
    pub created_at: String,
}

impl UserProfile {
    /// The status line and its expiry as of `now_ms`, or `("", 0)` once it
    /// has lapsed — so a status set a week ago is not handed to a client
    /// that connects today just because nobody came along to clear it.
    pub fn active_status(&self, now_ms: i64) -> (&str, i64) {
        if self.status_expires_at != 0 && self.status_expires_at <= now_ms {
            ("", 0)
        } else {
            (&self.status_text, self.status_expires_at)
        }
    }
}

/// Update the profile fields of a user's binding row. Only the fields present
/// in `display_name`/`about` are written, so a client may edit one without
/// clobbering the other; an empty string clears a field. Returns `true` if the
/// user has a binding row — users without one (e.g. bots) carry no profile.
pub async fn set_user_profile(
    db: &Db,
    user_name: &str,
    display_name: Option<&str>,
    about: Option<&str>,
) -> Result<bool, DbError> {
    if display_name.is_none() && about.is_none() {
        return Ok(true);
    }
    let user_name = user_name.to_owned();
    let display_name = display_name.map(str::to_owned);
    let about = about.map(str::to_owned);
    db.call_db(move |conn| {
        // COALESCE keeps the stored value when the corresponding parameter is
        // NULL, which is how "field not present in the frame" is expressed.
        let updated = conn.execute(
            "UPDATE user_keys SET display_name = COALESCE(?2, display_name), \
             about = COALESCE(?3, about) WHERE user_name = ?1",
            params![user_name, display_name, about],
        )?;
        Ok(updated > 0)
    })
    .await
}

/// Set (or with an empty string clear) a user's custom status line, with its
/// expiry in Unix milliseconds (0 for never). Returns `true` if the user has a
/// binding row.
pub async fn set_user_status_text(
    db: &Db,
    user_name: &str,
    text: &str,
    expires_at: i64,
) -> Result<bool, DbError> {
    let user_name = user_name.to_owned();
    let text = text.to_owned();
    db.call_db(move |conn| {
        let updated = conn.execute(
            "UPDATE user_keys SET status_text = ?2, status_expires_at = ?3 WHERE user_name = ?1",
            params![user_name, text, expires_at],
        )?;
        Ok(updated > 0)
    })
    .await
}

/// Set (or with an empty string clear) a user's nickname. Unlike the profile
/// fields this may be written by somebody else, which is why it is its own
/// statement: an authorized nickname change must never be able to carry a
/// display name or "about" edit along with it. Returns `true` if the user has
/// a binding row.
pub async fn set_user_nickname(db: &Db, user_name: &str, nickname: &str) -> Result<bool, DbError> {
    let user_name = user_name.to_owned();
    let nickname = nickname.to_owned();
    db.call_db(move |conn| {
        let updated = conn.execute(
            "UPDATE user_keys SET nickname = ?2 WHERE user_name = ?1",
            params![user_name, nickname],
        )?;
        Ok(updated > 0)
    })
    .await
}

/// Every known user's profile, for the snapshot sent to new clients.
pub async fn get_all_profiles(db: &Db) -> Result<Vec<UserProfile>, DbError> {
    db.call_db(|conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT user_name, display_name, nickname, about, status_text, status_expires_at, \
             created_at FROM user_keys",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(UserProfile {
                    user_name: row.get(0)?,
                    display_name: row.get(1)?,
                    nickname: row.get(2)?,
                    about: row.get(3)?,
                    status_text: row.get(4)?,
                    status_expires_at: row.get(5)?,
                    created_at: row.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
    .await
}

/// A single user's profile. `None` when the name has no binding.
pub async fn get_user_profile(db: &Db, user_name: &str) -> Result<Option<UserProfile>, DbError> {
    let user_name = user_name.to_owned();
    db.call_db(move |conn| {
        conn.query_row(
            "SELECT user_name, display_name, nickname, about, status_text, status_expires_at, \
             created_at FROM user_keys \
             WHERE user_name = ?1",
            params![user_name],
            |row| {
                Ok(UserProfile {
                    user_name: row.get(0)?,
                    display_name: row.get(1)?,
                    nickname: row.get(2)?,
                    about: row.get(3)?,
                    status_text: row.get(4)?,
                    status_expires_at: row.get(5)?,
                    created_at: row.get(6)?,
                })
            },
        )
        .optional()
    })
    .await
}

/// Release the binding for a user name so a new key may claim it.
/// Returns `true` if a binding existed.
pub async fn unbind_user_name(db: &Db, user_name: &str) -> Result<bool, DbError> {
    let user_name = user_name.to_owned();
    db.call_db(move |conn| {
        let affected = conn.execute(
            "DELETE FROM user_keys WHERE user_name = ?1",
            params![user_name],
        )?;
        Ok(affected > 0)
    })
    .await
}
