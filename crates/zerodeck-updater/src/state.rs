use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

use crate::preview::PreviewSession;
use crate::schema::{Schema, SchemaFile};
use crate::{AuthorizedRelease, Channel, GenerationId};

/// Current on-disk [`UpdateState`] schema version.
pub const UPDATE_STATE_SCHEMA: u32 = 1;

/// Current on-disk [`CatalogState`] schema version.
pub const CATALOG_STATE_SCHEMA: u32 = 1;

/// Durable state shared by the update, apply, and recovery helpers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateState {
    /// Schema version of this document.
    #[serde(default)]
    pub schema: u32,
    /// The healthy generation that is currently installed.
    #[serde(default)]
    pub last_confirmed: Option<GenerationId>,
    /// The most recent distinct healthy generation, retained for offline recovery.
    #[serde(default)]
    pub rollback_target: Option<GenerationId>,
    /// Digests rejected by a failed trial and never selected again without review.
    #[serde(default)]
    pub quarantined: Vec<GenerationId>,
    /// The single in-flight activation transaction, when one exists.
    #[serde(default)]
    pub pending: Option<PendingTransaction>,
    /// The development preview the installation is currently in, until the operator leaves it.
    #[serde(default)]
    pub preview: Option<PreviewSession>,
    /// Redacted terminal result of the most recent activation or recovery, for `status`.
    #[serde(default)]
    pub last_result: Option<String>,
    /// Redacted failure reason of the most recent activation or recovery, for `status`.
    #[serde(default)]
    pub last_error: Option<String>,
}

impl UpdateState {
    /// Creates an empty state document at the current schema version.
    #[must_use]
    pub fn new() -> Self {
        Self {
            schema: UPDATE_STATE_SCHEMA,
            last_confirmed: None,
            rollback_target: None,
            quarantined: Vec::new(),
            pending: None,
            preview: None,
            last_result: None,
            last_error: None,
        }
    }

    /// Commits the pending candidate as the healthy generation.
    ///
    /// The previous `last_confirmed` becomes `rollback_target` when it differs from the candidate.
    /// Without a pending transaction this does nothing.
    pub fn confirm(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let requested_rollback = pending
            .rollback_target
            .clone()
            .filter(|generation| generation != &pending.candidate);
        let confirmed_preview = pending.preview.clone();
        let preview_exit = pending.preview_exit;
        let candidate = pending.candidate.clone();
        // Capture the session being left before any field is replaced: the anchor is the only
        // generation that may remain a rollback target once the preview ends.
        let leaving_preview = self
            .preview
            .as_ref()
            .is_some_and(|session| preview_exit || session.anchor.as_ref() == Some(&candidate));
        let anchor = self
            .preview
            .as_ref()
            .and_then(|session| session.anchor.clone());
        let previous = self.last_confirmed.replace(candidate.clone());
        if let Some(requested) = requested_rollback {
            self.rollback_target = Some(requested);
        } else if leaving_preview {
            // The generation we just left is the preview itself; keeping it as a plain rollback
            // target would reactivate preview bytes after the session ends. Fall back to the
            // pre-preview anchor, or nothing when we are already returning to it.
            self.rollback_target = anchor.filter(|generation| generation != &candidate);
        } else if let Some(previous) = previous
            && previous != candidate
        {
            self.rollback_target = Some(previous);
        }
        if let Some(session) = confirmed_preview {
            // A preview may replace another preview; the rollback target is always the original
            // pre-preview anchor, never the preview generation being replaced.
            self.rollback_target = session
                .anchor
                .clone()
                .filter(|generation| generation != &candidate);
            self.preview = Some(session);
        } else if preview_exit
            || self
                .preview
                .as_ref()
                .is_some_and(|session| session.anchor.as_ref() == Some(&candidate))
        {
            // Returning to the pre-preview anchor leaves the preview.
            self.preview = None;
        }
    }

    /// Abandons a failed trial without changing the confirmed or rollback generations.
    pub fn revert(&mut self) {
        self.pending = None;
    }

    /// Records a rejected digest, keeping the quarantine list free of duplicates.
    pub fn quarantine(&mut self, generation: GenerationId) {
        if !self.quarantined.contains(&generation) {
            self.quarantined.push(generation);
        }
    }
}

impl Default for UpdateState {
    fn default() -> Self {
        Self::new()
    }
}

/// One durable activation attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingTransaction {
    /// Unique operation identifier for idempotent retries.
    pub id: Uuid,
    /// The healthy active generation before the trial.
    #[serde(default)]
    pub previous: Option<GenerationId>,
    /// The generation being tried.
    pub candidate: GenerationId,
    /// Last completed activation step.
    pub phase: TransactionPhase,
    /// Whether the daemon was running before the apply stopped it.
    #[serde(default)]
    pub was_running: bool,
    /// Whether the candidate was durably attempted for startup.
    ///
    /// Pre-start failures remain recoverable without quarantining the candidate.
    #[serde(default)]
    pub start_attempted: bool,
    /// Rollback generation to retain when this transaction is confirmed.
    ///
    /// A bootstrap conversion can promise a rollback target that differs from `last_confirmed`
    /// (or exists while `last_confirmed` is absent). Persisting it here makes confirmation keep
    /// that generation through GC instead of deriving the target only from the old confirmation.
    #[serde(default)]
    pub rollback_target: Option<GenerationId>,
    /// Preview session this transaction is entering, when the candidate is a preview.
    #[serde(default)]
    pub preview: Option<PreviewSession>,
    /// Whether confirming this transaction leaves the active preview session.
    #[serde(default)]
    pub preview_exit: bool,
}

/// Durable progress markers for a pending activation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionPhase {
    /// The transaction intent is durable, before the service is stopped.
    Prepared,
    /// The daemon was stopped for activation.
    Stopped,
    /// The active reference was switched to the candidate.
    Switched,
    /// The candidate is starting and awaiting readiness confirmation.
    Verifying,
    /// Readiness succeeded and the state commit is pending.
    Confirmed,
    /// A failed trial is being reverted to the previous generation.
    Reverting,
}

impl Schema for UpdateState {
    const SCHEMA: u32 = UPDATE_STATE_SCHEMA;
    const MODE: u32 = 0o600;

    fn schema(&self) -> u32 {
        self.schema
    }

    fn after_write(&self, path: &std::path::Path) {
        crate::public_status::write_best_effort(path, self);
    }
}

/// JSON persistence for [`UpdateState`].
pub type StateStore = SchemaFile<UpdateState>;

/// Persisted outcome of the freshest successful trusted catalog verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogState {
    /// Schema version of this document.
    #[serde(default)]
    pub schema: u32,
    /// Unix seconds of the last successful trusted metadata verification.
    #[serde(default)]
    pub last_verified_at: Option<u64>,
    /// Unix seconds at which the trusted metadata expires.
    #[serde(default)]
    pub expires_at: Option<u64>,
    /// The release selected from the freshest trusted metadata, if any.
    #[serde(default)]
    pub authorization: Option<AuthorizedRelease>,
    /// The selection inputs that produced `authorization`.
    #[serde(default)]
    pub selection: Option<SelectionRecord>,
    /// Highest verified channel `sequence` per channel; an older document is a replay.
    #[serde(default)]
    pub channel_sequences: BTreeMap<String, u64>,
}

/// Persisted selection policy for the currently authorized release.
///
/// `enqueue_upgrade` rechecks the signed channel, the running updater version, and the installed
/// generation against this record. A Stable client therefore cannot silently activate a Testing
/// selection, a downgrade, or a release that requires a newer controller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionRecord {
    /// Channel the operator explicitly selected for this authorization.
    pub channel: Channel,
    /// Updater version that made the selection.
    pub updater_version: Version,
    /// Installed version observed at selection time.
    #[serde(default)]
    pub installed_version: Option<Version>,
    /// Installed generation digest observed at selection time.
    #[serde(default)]
    pub installed_digest: Option<GenerationId>,
}

impl CatalogState {
    /// Creates an empty catalog state document at the current schema version.
    #[must_use]
    pub fn new() -> Self {
        Self {
            schema: CATALOG_STATE_SCHEMA,
            last_verified_at: None,
            expires_at: None,
            authorization: None,
            selection: None,
            channel_sequences: BTreeMap::new(),
        }
    }
}

impl Default for CatalogState {
    fn default() -> Self {
        Self::new()
    }
}

impl Schema for CatalogState {
    const SCHEMA: u32 = CATALOG_STATE_SCHEMA;
    const MODE: u32 = 0o600;

    fn schema(&self) -> u32 {
        self.schema
    }
}

/// JSON persistence for [`CatalogState`] under the owned update state root.
pub type CatalogStateStore = SchemaFile<CatalogState>;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use uuid::Uuid;

    use super::{PendingTransaction, StateStore, TransactionPhase, UpdateState};
    use crate::{GenerationId, UpdateError};

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "zerodeck-state-{label}-{}-{}",
                std::process::id(),
                NEXT_DIR.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create temp test dir");
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn generation_id(fill: char) -> GenerationId {
        GenerationId::new(fill.to_string().repeat(64)).expect("valid generation id")
    }

    fn pending(previous: Option<GenerationId>, candidate: GenerationId) -> PendingTransaction {
        PendingTransaction {
            id: Uuid::new_v4(),
            previous,
            candidate,
            phase: TransactionPhase::Switched,
            was_running: true,
            start_attempted: true,
            rollback_target: None,
            preview: None,
            preview_exit: false,
        }
    }

    #[test]
    fn a_preview_exit_clears_the_session() {
        use crate::{PreviewScope, PreviewSession};

        let base = generation_id('a');
        let candidate = generation_id('b');
        let mut state = UpdateState {
            last_confirmed: Some(candidate.clone()),
            preview: Some(PreviewSession {
                schema: crate::PREVIEW_SESSION_SCHEMA,
                pr: 7,
                tested_sha: "c".repeat(40),
                scope: PreviewScope::Managed,
                version: "0.1.4".to_owned(),
                build_id: "build-preview".to_owned(),
                digest: candidate.clone(),
                anchor: Some(base),
                anchor_channel: None,
                previous_preview: None,
                entered_at: 1,
                expires: u64::MAX,
            }),
            ..UpdateState::new()
        };
        state.pending = Some(PendingTransaction {
            preview_exit: true,
            ..pending(None, generation_id('d'))
        });
        state.confirm();
        assert!(state.preview.is_none());
    }

    fn preview_session(digest: GenerationId, anchor: GenerationId) -> crate::PreviewSession {
        use crate::PreviewScope;

        crate::PreviewSession {
            schema: crate::PREVIEW_SESSION_SCHEMA,
            pr: 7,
            tested_sha: "c".repeat(40),
            scope: PreviewScope::Managed,
            version: "0.1.4".to_owned(),
            build_id: "build-preview".to_owned(),
            digest,
            anchor: Some(anchor),
            anchor_channel: None,
            previous_preview: None,
            entered_at: 1,
            expires: u64::MAX,
        }
    }

    #[test]
    fn leaving_a_preview_offline_does_not_keep_the_preview_as_rollback_target() {
        let base = generation_id('a');
        let candidate = generation_id('b');
        let mut state = UpdateState {
            last_confirmed: Some(candidate.clone()),
            rollback_target: Some(base.clone()),
            preview: Some(preview_session(candidate.clone(), base.clone())),
            ..UpdateState::new()
        };
        // `preview leave --offline` enqueues an ordinary rollback to the anchor.
        state.pending = Some(pending(Some(candidate), base.clone()));

        state.confirm();

        assert_eq!(state.last_confirmed, Some(base));
        assert!(state.preview.is_none());
        assert_eq!(
            state.rollback_target, None,
            "the preview generation must never become a plain rollback target"
        );
    }

    #[test]
    fn leaving_a_preview_for_a_channel_keeps_the_anchor_as_rollback_target() {
        let base = generation_id('a');
        let candidate = generation_id('b');
        let channel = generation_id('c');
        let mut state = UpdateState {
            last_confirmed: Some(candidate.clone()),
            rollback_target: Some(base.clone()),
            preview: Some(preview_session(candidate, base.clone())),
            ..UpdateState::new()
        };
        state.pending = Some(PendingTransaction {
            preview_exit: true,
            ..pending(Some(generation_id('b')), channel.clone())
        });

        state.confirm();

        assert_eq!(state.last_confirmed, Some(channel));
        assert!(state.preview.is_none());
        assert_eq!(
            state.rollback_target,
            Some(base),
            "leaving for a channel must fall back to the pre-preview anchor"
        );
    }

    #[test]
    fn replacing_a_preview_keeps_the_original_anchor_out_of_the_rollback_target() {
        let anchor = generation_id('a');
        let old = generation_id('b');
        let new = generation_id('c');
        let mut state = UpdateState {
            last_confirmed: Some(old.clone()),
            rollback_target: Some(anchor.clone()),
            preview: Some(preview_session(old.clone(), anchor.clone())),
            ..UpdateState::new()
        };
        state.pending = Some(PendingTransaction {
            preview: Some(preview_session(new.clone(), anchor.clone())),
            rollback_target: Some(old.clone()),
            ..pending(Some(old), new.clone())
        });

        state.confirm();

        assert_eq!(state.rollback_target, Some(anchor));
        assert_eq!(state.preview.expect("new session").digest, new);
    }

    #[test]
    fn confirm_promotes_candidate_and_rotates_rollback_target() {
        let previous = generation_id('a');
        let candidate = generation_id('b');
        let mut state = UpdateState::new();
        state.last_confirmed = Some(previous.clone());
        state.pending = Some(pending(Some(previous.clone()), candidate.clone()));

        state.confirm();

        assert_eq!(state.last_confirmed, Some(candidate));
        assert_eq!(state.rollback_target, Some(previous));
        assert!(state.pending.is_none());
    }

    #[test]
    fn confirm_of_the_same_generation_keeps_a_distinct_rollback_target() {
        let current = generation_id('a');
        let rollback = generation_id('b');
        let mut state = UpdateState::new();
        state.last_confirmed = Some(current.clone());
        state.rollback_target = Some(rollback.clone());
        state.pending = Some(pending(Some(current.clone()), current.clone()));

        state.confirm();

        assert_eq!(state.last_confirmed, Some(current));
        assert_eq!(state.rollback_target, Some(rollback));
    }

    #[test]
    fn revert_leaves_confirmed_and_rollback_target_unchanged() {
        let confirmed = generation_id('a');
        let rollback = generation_id('b');
        let candidate = generation_id('c');
        let mut state = UpdateState::new();
        state.last_confirmed = Some(confirmed.clone());
        state.rollback_target = Some(rollback.clone());
        state.pending = Some(pending(Some(confirmed.clone()), candidate));

        state.revert();

        assert_eq!(state.last_confirmed, Some(confirmed));
        assert_eq!(state.rollback_target, Some(rollback));
        assert!(state.pending.is_none());
    }

    #[test]
    fn state_store_defaults_missing_state_and_roundtrips() {
        let dir = TestDir::new("roundtrip");
        let store = StateStore::new(dir.0.join("state.json"));
        let empty = store.read().expect("missing state defaults");
        assert_eq!(empty, UpdateState::new());

        let mut state = UpdateState::new();
        state.last_confirmed = Some(generation_id('a'));
        state.rollback_target = Some(generation_id('b'));
        state.quarantined.push(generation_id('c'));
        state.pending = Some(pending(state.last_confirmed.clone(), generation_id('d')));
        store.write(&state).expect("persist state");
        assert_eq!(store.read().expect("read persisted state"), state);
    }

    #[test]
    fn state_store_rejects_unknown_schema() {
        let dir = TestDir::new("schema");
        let path = dir.0.join("state.json");
        fs::write(&path, br#"{"schema": 2}"#).expect("seed unknown schema");
        let store = StateStore::new(&path);

        let err = store.read().expect_err("unknown schema must fail");
        assert!(matches!(err, UpdateError::UnsupportedSchema(2)));

        let mut state = UpdateState::new();
        state.schema = 2;
        let err = store
            .write(&state)
            .expect_err("unknown schema must not persist");
        assert!(matches!(err, UpdateError::UnsupportedSchema(2)));
    }

    #[cfg(unix)]
    #[test]
    fn state_and_catalog_stores_write_private_0600_mode() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TestDir::new("private-mode");
        let state_path = dir.0.join("update.json");
        let catalog_path = dir.0.join("catalog.json");

        StateStore::new(&state_path)
            .write(&UpdateState::new())
            .expect("write update state");
        super::CatalogStateStore::new(&catalog_path)
            .write(&super::CatalogState::new())
            .expect("write catalog state");

        let state_mode = fs::metadata(&state_path)
            .expect("stat update.json")
            .permissions()
            .mode()
            & 0o777;
        let catalog_mode = fs::metadata(&catalog_path)
            .expect("stat catalog.json")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(state_mode, 0o600, "update.json must be 0600");
        assert_eq!(catalog_mode, 0o600, "catalog.json must be 0600");
    }
}
