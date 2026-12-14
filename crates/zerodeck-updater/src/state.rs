use semver::Version;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

use crate::preview::PreviewSession;
use crate::schema::{Schema, SchemaFile};
use crate::{AuthorizedRelease, Channel, GenerationId, ReleaseIdentity};

/// Current on-disk [`UpdateState`] schema version.
pub const UPDATE_STATE_SCHEMA: u32 = 2;

/// Current on-disk [`CatalogState`] schema version.
pub const CATALOG_STATE_SCHEMA: u32 = 1;

/// Current on-disk [`TrustState`] schema version.
pub const TRUST_STATE_SCHEMA: u32 = 1;
/// Data schema understood by this controller.
pub const CURRENT_DATA_SCHEMA: u32 = 1;

/// One confirmed generation plus the policy that selected it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmedGeneration {
    /// The healthy active generation.
    pub generation: GenerationId,
    /// Selection policy that produced this generation.
    pub selection: Selection,
    /// Data schema this generation understands.
    #[serde(default = "default_data_schema")]
    pub data_schema: u32,
}

fn default_data_schema() -> u32 {
    1
}

impl ConfirmedGeneration {
    /// Builds a confirmed generation with an unknown selection.
    #[must_use]
    pub fn unknown(generation: GenerationId) -> Self {
        Self {
            generation,
            selection: Selection::Unknown,
            data_schema: 1,
        }
    }
}

/// Operator selection policy for the active generation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    /// The controller has no trustworthy record of how the release was selected.
    #[default]
    Unknown,
    /// Follow a signed channel.
    Follow(Channel),
    /// Keep one exact release; upgrades never move it silently.
    Pinned(ReleaseIdentity),
}

/// Identity of the installed host transaction (controller, units, recovery binary).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostIdentity {
    /// Host/controller version.
    pub version: Version,
    /// Digest of the installer/controller bundle.
    pub digest: GenerationId,
    /// Deterministic digest of the installed systemd units.
    pub units_digest: String,
    /// Minimum controller version required by this host.
    pub min_controller: Version,
}

/// Durable state shared by the update, apply, and recovery helpers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateState {
    /// Schema version of this document.
    #[serde(default)]
    pub schema: u32,
    /// The healthy generation that is currently installed.
    #[serde(default)]
    pub confirmed: Option<ConfirmedGeneration>,
    /// The most recent distinct healthy generation, retained for offline recovery.
    #[serde(default)]
    pub rollback_target: Option<GenerationId>,
    /// Selection policy of the rollback generation, when known.
    #[serde(default)]
    pub rollback_selection: Option<Selection>,
    /// Data schema of the rollback generation.
    #[serde(default = "default_data_schema")]
    pub rollback_data_schema: u32,
    /// Digests rejected by a failed trial and never selected again without review.
    #[serde(default)]
    pub quarantined: Vec<GenerationId>,
    /// The single in-flight activation transaction, when one exists.
    #[serde(default)]
    pub pending: Option<PendingTransaction>,
    /// Installed host transaction identity.
    #[serde(default)]
    pub host: Option<HostIdentity>,
    /// The development preview the installation is currently in, until the operator leaves it.
    #[serde(default)]
    pub preview: Option<PreviewSession>,
    /// Id of the last transaction whose state commit is durable.
    #[serde(default)]
    pub last_committed_transaction: Option<Uuid>,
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
            confirmed: None,
            rollback_target: None,
            rollback_selection: None,
            rollback_data_schema: CURRENT_DATA_SCHEMA,
            quarantined: Vec::new(),
            pending: None,
            host: None,
            preview: None,
            last_committed_transaction: None,
            last_result: None,
            last_error: None,
        }
    }

    /// The confirmed generation digest, when one exists.
    #[must_use]
    pub fn confirmed_generation(&self) -> Option<&GenerationId> {
        self.confirmed
            .as_ref()
            .map(|confirmed| &confirmed.generation)
    }

    /// Whether `generation` is the confirmed one.
    #[must_use]
    pub fn is_confirmed(&self, generation: &GenerationId) -> bool {
        self.confirmed_generation() == Some(generation)
    }

    /// Records a confirmed generation, preserving the previous selection when none is supplied.
    pub fn set_confirmed(
        &mut self,
        generation: GenerationId,
        selection: Selection,
        data_schema: u32,
    ) {
        self.confirmed = Some(ConfirmedGeneration {
            generation,
            selection,
            data_schema,
        });
    }

    /// Commits the pending candidate as the healthy generation.
    ///
    /// The previous confirmed generation becomes `rollback_target` when it differs from the
    /// candidate. Without a pending runtime transaction this does nothing.
    pub fn confirm(&mut self) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let Some(candidate) = pending.runtime_candidate().cloned() else {
            // A host-only transaction is committed by the host transaction, not the runtime state.
            self.pending = Some(pending);
            return;
        };
        let requested_rollback = pending
            .rollback_target
            .clone()
            .filter(|generation| generation != &candidate);
        let confirmed_preview = pending.preview.clone();
        let preview_exit = pending.preview_exit;
        let leaving_preview = self.preview.as_ref().is_some_and(|session| {
            preview_exit
                || session
                    .anchor
                    .as_ref()
                    .is_some_and(|anchor| anchor.generation == candidate)
        });
        let anchor = self.preview.as_ref().and_then(|session| {
            session
                .anchor
                .as_ref()
                .map(|anchor| anchor.generation.clone())
        });
        let previous = self
            .confirmed
            .as_ref()
            .map(|confirmed| confirmed.generation.clone());
        let previous_selection = self
            .confirmed
            .as_ref()
            .map_or_default(|confirmed| confirmed.selection.clone());
        let previous_schema = self
            .confirmed
            .as_ref()
            .map_or(CURRENT_DATA_SCHEMA, |confirmed| confirmed.data_schema);
        let selection = if pending.selection == Selection::Unknown {
            previous_selection.clone()
        } else {
            pending.selection.clone()
        };
        let data_schema = pending.data_schema;
        self.set_confirmed(candidate.clone(), selection, data_schema);
        match &pending.operation {
            PendingOperation::Host { candidate, .. } => self.host = Some(candidate.clone()),
            PendingOperation::HostAndRuntime { candidate_host, .. } => {
                self.host = Some(candidate_host.clone());
            }
            PendingOperation::Runtime { .. } => {}
        }
        if let Some(requested) = requested_rollback {
            self.rollback_target = Some(requested);
            self.rollback_selection = None;
        } else if leaving_preview {
            // The generation we just left is the preview itself; keeping it as a plain rollback
            // target would reactivate preview bytes after the session ends.
            self.rollback_target = anchor.filter(|generation| generation != &candidate);
            self.rollback_selection = None;
        } else if let Some(previous) = previous
            && previous != candidate
        {
            self.rollback_target = Some(previous);
            self.rollback_selection = Some(previous_selection);
            self.rollback_data_schema = previous_schema;
        }
        if let Some(session) = confirmed_preview {
            self.rollback_target = session
                .anchor
                .as_ref()
                .map(|anchor| anchor.generation.clone())
                .filter(|generation| generation != &candidate);
            self.preview = Some(session);
        } else if preview_exit
            || self.preview.as_ref().is_some_and(|session| {
                session
                    .anchor
                    .as_ref()
                    .is_some_and(|anchor| anchor.generation == candidate)
            })
        {
            self.preview = None;
        }
        self.last_committed_transaction = Some(pending.id);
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

impl UpdateState {
    #[allow(clippy::too_many_lines)]
    fn migrate_v1(bytes: &[u8]) -> Result<Self, crate::UpdateError> {
        Self::migrate_v1_at(bytes, None)
    }

    #[allow(clippy::too_many_lines)]
    fn migrate_v1_at(
        bytes: &[u8],
        path: Option<&std::path::Path>,
    ) -> Result<Self, crate::UpdateError> {
        #[derive(Deserialize)]
        struct V1Preview {
            pr: u64,
            tested_sha: String,
            scope: crate::PreviewScope,
            version: String,
            build_id: String,
            digest: GenerationId,
            #[serde(default)]
            anchor: Option<GenerationId>,
            #[serde(default)]
            anchor_channel: Option<Channel>,
            #[serde(default)]
            previous_preview: Option<GenerationId>,
            entered_at: u64,
            expires: u64,
        }
        #[derive(Deserialize)]
        struct V1Pending {
            id: Uuid,
            #[serde(default)]
            previous: Option<GenerationId>,
            candidate: GenerationId,
            phase: TransactionPhase,
            #[serde(default)]
            was_running: bool,
            #[serde(default)]
            start_attempted: bool,
            #[serde(default)]
            rollback_target: Option<GenerationId>,
            #[serde(default)]
            preview: Option<V1Preview>,
            #[serde(default)]
            preview_exit: bool,
        }
        #[derive(Deserialize)]
        struct V1State {
            #[serde(default)]
            last_confirmed: Option<GenerationId>,
            #[serde(default)]
            rollback_target: Option<GenerationId>,
            #[serde(default)]
            quarantined: Vec<GenerationId>,
            #[serde(default)]
            pending: Option<V1Pending>,
            #[serde(default)]
            preview: Option<V1Preview>,
            #[serde(default)]
            last_result: Option<String>,
            #[serde(default)]
            last_error: Option<String>,
        }
        impl V1Preview {
            fn session(self) -> PreviewSession {
                PreviewSession {
                    schema: crate::PREVIEW_SESSION_SCHEMA,
                    pr: self.pr,
                    tested_sha: self.tested_sha,
                    scope: self.scope,
                    version: self.version,
                    build_id: self.build_id,
                    digest: self.digest,
                    assets: None,
                    anchor: self.anchor.map(|generation| ConfirmedGeneration {
                        generation,
                        selection: self
                            .anchor_channel
                            .map_or(Selection::Unknown, Selection::Follow),
                        data_schema: CURRENT_DATA_SCHEMA,
                    }),
                    anchor_host: None,
                    anchor_host_backup: None,
                    previous_preview: self.previous_preview,
                    entered_at: self.entered_at,
                    expires: self.expires,
                }
            }
        }
        let old: V1State = serde_json::from_slice(bytes).map_err(crate::UpdateError::Json)?;
        let mut state = Self::new();
        state.rollback_target.clone_from(&old.rollback_target);
        state.quarantined = old.quarantined;
        state.last_result = old.last_result;
        state.last_error = old.last_error;
        let current = path
            .and_then(|path| path.parent())
            .and_then(|state_dir| state_dir.parent())
            .and_then(|root| std::fs::read_to_string(root.join("current")).ok())
            .and_then(|value| GenerationId::new(value.trim()).ok());
        let mut note = None;
        let mut confirmed = old.last_confirmed.clone();
        if let Some(pending) = old.pending {
            let already_confirmed = pending.phase == TransactionPhase::Confirmed
                && old.last_confirmed.as_ref() == Some(&pending.candidate);
            if already_confirmed {
                confirmed = Some(pending.candidate.clone());
                note = Some(format!("migrated confirmed transaction {}", pending.id));
            } else if current.as_ref() == Some(&pending.candidate) {
                if old.last_confirmed.as_ref() == Some(&pending.candidate) {
                    // The v1 state already recorded this generation as confirmed; the stale
                    // pending record is the interrupted re-activation, not a new candidate.
                    note = Some(format!(
                        "dropped stale pending re-activation {} for confirmed {}",
                        pending.id, pending.candidate
                    ));
                } else {
                    let mut transaction = PendingTransaction::runtime(
                        pending.id,
                        pending.previous.clone(),
                        pending.candidate.clone(),
                        pending.phase,
                    );
                    transaction.was_running = pending.was_running;
                    transaction.start_attempted = pending.start_attempted;
                    transaction
                        .rollback_target
                        .clone_from(&pending.rollback_target);
                    transaction.preview = pending.preview.map(V1Preview::session);
                    transaction.preview_exit = pending.preview_exit;
                    state.pending = Some(transaction);
                    note = Some(format!(
                        "reconciled v1 pending transaction {} in phase {:?}; current points at {}",
                        pending.id, pending.phase, pending.candidate
                    ));
                }
            } else {
                note = Some(format!(
                    "dropped v1 transaction {} in phase {:?}; current is {} and candidate {} was not active",
                    pending.id,
                    pending.phase,
                    current.map_or_else(|| "absent".to_owned(), |current| current.to_string()),
                    pending.candidate
                ));
            }
        }
        if let Some(generation) = confirmed {
            state.confirmed = Some(ConfirmedGeneration::unknown(generation));
        }
        state.preview = old.preview.map(V1Preview::session);
        if let Some(note) = note {
            state.last_result = Some(note);
        }
        Ok(state)
    }
}

/// What a pending transaction is allowed to change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingOperation {
    /// Replace one runtime generation.
    Runtime {
        /// Previous runtime generation.
        #[serde(default)]
        previous: Option<GenerationId>,
        /// Candidate runtime generation.
        candidate: GenerationId,
    },
    /// Replace the host transaction (controller, units, recovery) only.
    Host {
        /// Previous host identity.
        #[serde(default)]
        previous: Option<HostIdentity>,
        /// Candidate host identity.
        candidate: HostIdentity,
    },
    /// Replace the host and the runtime together.
    HostAndRuntime {
        /// Previous runtime generation.
        #[serde(default)]
        previous: Option<GenerationId>,
        /// Candidate runtime generation.
        candidate: GenerationId,
        /// Previous host identity.
        #[serde(default)]
        previous_host: Option<HostIdentity>,
        /// Candidate host identity.
        candidate_host: HostIdentity,
    },
}

/// One durable activation attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingTransaction {
    /// Unique operation identifier for idempotent retries.
    pub id: Uuid,
    /// What the transaction changes.
    pub operation: PendingOperation,
    /// Last completed activation step.
    pub phase: TransactionPhase,
    /// Whether the daemon was running before the apply stopped it.
    #[serde(default)]
    pub was_running: bool,
    /// Whether the candidate was durably attempted for startup.
    #[serde(default)]
    pub start_attempted: bool,
    /// Rollback generation to retain when this transaction is confirmed.
    #[serde(default)]
    pub rollback_target: Option<GenerationId>,
    /// Selection policy of the candidate.
    #[serde(default)]
    pub selection: Selection,
    /// Data schema of the candidate.
    #[serde(default = "default_data_schema")]
    pub data_schema: u32,
    /// Preview session this transaction is entering, when the candidate is a preview.
    #[serde(default)]
    pub preview: Option<PreviewSession>,
    /// Whether confirming this transaction leaves the active preview session.
    #[serde(default)]
    pub preview_exit: bool,
}

impl PendingTransaction {
    /// Creates a runtime transaction.
    #[must_use]
    pub fn runtime(
        id: Uuid,
        previous: Option<GenerationId>,
        candidate: GenerationId,
        phase: TransactionPhase,
    ) -> Self {
        Self {
            id,
            operation: PendingOperation::Runtime {
                previous,
                candidate,
            },
            phase,
            was_running: false,
            start_attempted: false,
            rollback_target: None,
            selection: Selection::Unknown,
            data_schema: CURRENT_DATA_SCHEMA,
            preview: None,
            preview_exit: false,
        }
    }

    /// The runtime candidate; panics for a host-only transaction.
    #[must_use]
    pub fn candidate(&self) -> &GenerationId {
        self.runtime_candidate()
            .expect("runtime transaction has a candidate")
    }

    /// The previous runtime generation, if any.
    #[must_use]
    pub fn previous(&self) -> Option<&GenerationId> {
        self.runtime_previous()
    }

    /// The runtime candidate, when this transaction changes the runtime.
    #[must_use]
    pub fn runtime_candidate(&self) -> Option<&GenerationId> {
        match &self.operation {
            PendingOperation::Runtime { candidate, .. }
            | PendingOperation::HostAndRuntime { candidate, .. } => Some(candidate),
            PendingOperation::Host { .. } => None,
        }
    }

    /// The previous runtime generation, when this transaction changes the runtime.
    #[must_use]
    pub fn runtime_previous(&self) -> Option<&GenerationId> {
        match &self.operation {
            PendingOperation::Runtime { previous, .. }
            | PendingOperation::HostAndRuntime { previous, .. } => previous.as_ref(),
            PendingOperation::Host { .. } => None,
        }
    }

    /// The host candidate, when this transaction changes the host.
    #[must_use]
    pub fn host_candidate(&self) -> Option<&HostIdentity> {
        match &self.operation {
            PendingOperation::Host { candidate, .. }
            | PendingOperation::HostAndRuntime {
                candidate_host: candidate,
                ..
            } => Some(candidate),
            PendingOperation::Runtime { .. } => None,
        }
    }
}

/// Durable progress markers for a pending activation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionPhase {
    /// The transaction intent is durable, before the service is stopped.
    Prepared,
    /// The transaction journal has been written and mutation may begin.
    Journaled,
    /// The daemon was stopped for activation.
    Stopped,
    /// The active reference was switched to the candidate.
    Switched,
    /// The candidate is starting and awaiting readiness confirmation.
    Verifying,
    /// All mutations are durable; the commit marker is being written.
    Committing,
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

    fn migrate(bytes: &[u8], from: u32) -> Option<Result<Self, crate::UpdateError>> {
        (from == 1).then(|| Self::migrate_v1(bytes))
    }

    fn migrate_at(
        bytes: &[u8],
        from: u32,
        path: &std::path::Path,
    ) -> Option<Result<Self, crate::UpdateError>> {
        (from == 1).then(|| Self::migrate_v1_at(bytes, Some(path)))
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
}

/// Persisted selection policy for the currently authorized release.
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

/// Monotonic trust state that rollback and install recovery must never restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustState {
    /// Schema version.
    #[serde(default)]
    pub schema: u32,
    /// Highest verified channel sequence per channel.
    #[serde(default)]
    pub channel_sequences: BTreeMap<String, u64>,
    /// Highest accepted sequence for each independently renewed exact-release descriptor.
    #[serde(default)]
    pub descriptor_sequences: BTreeMap<String, u64>,
    /// Highest verified preview index sequence.
    #[serde(default)]
    pub preview_sequence: u64,
    /// Revoked preview descriptors, by `pr/digest`.
    #[serde(default)]
    pub preview_revocations: Vec<String>,
    /// Last successful trusted time observation.
    #[serde(default)]
    pub trusted_time: Option<u64>,
    /// Digest of the pinned trusted root that was last accepted.
    #[serde(default)]
    pub trusted_root: Option<String>,
    /// Digest of the pinned preview keyring that was last accepted.
    #[serde(default)]
    pub preview_root: Option<String>,
}

impl TrustState {
    /// Creates an empty trust state.
    #[must_use]
    pub fn new() -> Self {
        Self {
            schema: TRUST_STATE_SCHEMA,
            channel_sequences: BTreeMap::new(),
            descriptor_sequences: BTreeMap::new(),
            preview_sequence: 0,
            preview_revocations: Vec::new(),
            trusted_time: None,
            trusted_root: None,
            preview_root: None,
        }
    }
}

impl Default for TrustState {
    fn default() -> Self {
        Self::new()
    }
}

impl Schema for TrustState {
    const SCHEMA: u32 = TRUST_STATE_SCHEMA;
    const MODE: u32 = 0o600;

    fn schema(&self) -> u32 {
        self.schema
    }
}

/// JSON persistence for [`TrustState`] under the root-owned state directory.
pub type TrustStateStore = SchemaFile<TrustState>;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use uuid::Uuid;

    use super::{
        ConfirmedGeneration, HostIdentity, PendingOperation, PendingTransaction, Selection,
        StateStore, TransactionPhase, TrustState, TrustStateStore, UpdateState,
    };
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
            was_running: true,
            start_attempted: true,
            ..PendingTransaction::runtime(
                Uuid::new_v4(),
                previous,
                candidate,
                TransactionPhase::Switched,
            )
        }
    }

    #[test]
    fn a_preview_exit_clears_the_session() {
        use crate::{PreviewScope, PreviewSession};

        let base = generation_id('a');
        let candidate = generation_id('b');
        let mut state = UpdateState {
            confirmed: Some(ConfirmedGeneration::unknown(candidate.clone())),
            preview: Some(PreviewSession {
                schema: crate::PREVIEW_SESSION_SCHEMA,
                pr: 7,
                tested_sha: "c".repeat(40),
                scope: PreviewScope::Managed,
                version: "0.1.4".to_owned(),
                build_id: "build-preview".to_owned(),
                digest: candidate.clone(),
                assets: None,
                anchor: Some(ConfirmedGeneration::unknown(base)),
                anchor_host: None,
                anchor_host_backup: None,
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
            assets: None,
            anchor: Some(ConfirmedGeneration::unknown(anchor)),
            anchor_host: None,
            anchor_host_backup: None,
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
            confirmed: Some(ConfirmedGeneration::unknown(candidate.clone())),
            rollback_target: Some(base.clone()),
            preview: Some(preview_session(candidate.clone(), base.clone())),
            ..UpdateState::new()
        };
        state.pending = Some(pending(Some(candidate), base.clone()));

        state.confirm();

        assert_eq!(state.confirmed_generation(), Some(&base));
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
            confirmed: Some(ConfirmedGeneration::unknown(candidate.clone())),
            rollback_target: Some(base.clone()),
            preview: Some(preview_session(candidate, base.clone())),
            ..UpdateState::new()
        };
        state.pending = Some(PendingTransaction {
            preview_exit: true,
            ..pending(Some(generation_id('b')), channel.clone())
        });

        state.confirm();

        assert_eq!(state.confirmed_generation(), Some(&channel));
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
            confirmed: Some(ConfirmedGeneration::unknown(old.clone())),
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
    fn replacing_a_full_preview_preserves_the_original_anchor_host_and_backup() {
        use crate::{HostIdentity, PreviewScope, PreviewSession};

        let anchor = generation_id('a');
        let old = generation_id('b');
        let new = generation_id('c');
        let host = HostIdentity {
            version: semver::Version::parse("0.1.7").expect("version"),
            digest: generation_id('d'),
            units_digest: "e".repeat(64),
            min_controller: semver::Version::parse("0.1.7").expect("version"),
        };
        let mut state = UpdateState {
            confirmed: Some(ConfirmedGeneration::unknown(old.clone())),
            rollback_target: Some(anchor.clone()),
            preview: Some(PreviewSession {
                schema: crate::PREVIEW_SESSION_SCHEMA,
                pr: 7,
                tested_sha: "c".repeat(40),
                scope: PreviewScope::Full,
                version: "0.1.7".to_owned(),
                build_id: "build".to_owned(),
                digest: old.clone(),
                assets: None,
                anchor: Some(ConfirmedGeneration::unknown(anchor.clone())),
                anchor_host: Some(host.clone()),
                anchor_host_backup: Some(std::path::PathBuf::from("/tmp/anchor")),
                previous_preview: None,
                entered_at: 1,
                expires: u64::MAX,
            }),
            ..UpdateState::new()
        };
        state.pending = Some(PendingTransaction {
            preview: Some(PreviewSession {
                schema: crate::PREVIEW_SESSION_SCHEMA,
                pr: 7,
                tested_sha: "d".repeat(40),
                scope: PreviewScope::Full,
                version: "0.1.7".to_owned(),
                build_id: "build-2".to_owned(),
                digest: new.clone(),
                assets: None,
                anchor: Some(ConfirmedGeneration::unknown(anchor.clone())),
                anchor_host: Some(host.clone()),
                anchor_host_backup: Some(std::path::PathBuf::from("/tmp/anchor")),
                previous_preview: Some(old),
                entered_at: 2,
                expires: u64::MAX,
            }),
            ..pending(Some(anchor.clone()), new.clone())
        });

        state.confirm();

        let session = state.preview.expect("preview");
        assert_eq!(session.anchor.expect("anchor").generation, anchor);
        assert_eq!(session.anchor_host, Some(host));
        assert_eq!(
            session.anchor_host_backup.as_deref(),
            Some(std::path::Path::new("/tmp/anchor"))
        );
        assert_eq!(session.digest, new);
    }

    #[test]
    fn confirm_promotes_candidate_and_rotates_rollback_target() {
        let previous = generation_id('a');
        let candidate = generation_id('b');
        let mut state = UpdateState::new();
        state.set_confirmed(previous.clone(), Selection::Follow(crate::Channel::Beta), 1);
        state.pending = Some(pending(Some(previous.clone()), candidate.clone()));

        state.confirm();

        assert_eq!(state.confirmed_generation(), Some(&candidate));
        assert_eq!(state.rollback_target, Some(previous));
        assert_eq!(
            state.confirmed.as_ref().expect("confirmed").selection,
            Selection::Follow(crate::Channel::Beta)
        );
        assert!(state.last_committed_transaction.is_some());
    }

    #[test]
    fn confirm_of_the_same_generation_keeps_a_distinct_rollback_target() {
        let current = generation_id('a');
        let rollback = generation_id('b');
        let mut state = UpdateState::new();
        state.confirmed = Some(ConfirmedGeneration::unknown(current.clone()));
        state.rollback_target = Some(rollback.clone());
        state.pending = Some(pending(Some(current.clone()), current));

        state.confirm();

        assert_eq!(state.rollback_target, Some(rollback));
    }

    #[test]
    fn confirm_promotes_the_host_identity_from_a_host_and_runtime_transaction() {
        let previous = generation_id('a');
        let candidate = generation_id('b');
        let host = HostIdentity {
            version: semver::Version::parse("0.1.7").expect("version"),
            digest: candidate.clone(),
            units_digest: "e".repeat(64),
            min_controller: semver::Version::parse("0.1.7").expect("version"),
        };
        let mut transaction = pending(Some(previous), candidate.clone());
        transaction.operation = PendingOperation::HostAndRuntime {
            previous: Some(generation_id('a')),
            candidate: candidate.clone(),
            previous_host: None,
            candidate_host: host.clone(),
        };
        let mut state = UpdateState::new();
        state.pending = Some(transaction);
        state.confirm();
        assert_eq!(state.host, Some(host));
        assert_eq!(state.confirmed_generation(), Some(&candidate));
    }

    #[test]
    fn revert_leaves_confirmed_and_rollback_target_unchanged() {
        let confirmed = generation_id('a');
        let rollback = generation_id('b');
        let candidate = generation_id('c');
        let mut state = UpdateState::new();
        state.confirmed = Some(ConfirmedGeneration::unknown(confirmed.clone()));
        state.rollback_target = Some(rollback.clone());
        state.pending = Some(pending(Some(confirmed.clone()), candidate));

        state.revert();

        assert_eq!(state.confirmed_generation(), Some(&confirmed));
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
        state.confirmed = Some(ConfirmedGeneration::unknown(generation_id('a')));
        state.rollback_target = Some(generation_id('b'));
        state.quarantined.push(generation_id('c'));
        state.pending = Some(pending(
            state.confirmed_generation().cloned(),
            generation_id('d'),
        ));
        store.write(&state).expect("persist state");
        assert_eq!(store.read().expect("read persisted state"), state);
    }

    #[test]
    fn state_store_rejects_unknown_schema() {
        let dir = TestDir::new("schema");
        let path = dir.0.join("state.json");
        fs::write(&path, br#"{"schema": 3}"#).expect("seed unknown schema");
        let store = StateStore::new(&path);

        let err = store.read().expect_err("unknown schema must fail");
        assert!(matches!(err, UpdateError::UnsupportedSchema(3)));

        let mut state = UpdateState::new();
        state.schema = 3;
        let err = store
            .write(&state)
            .expect_err("unknown schema must not persist");
        assert!(matches!(err, UpdateError::UnsupportedSchema(3)));
    }

    #[test]
    fn migrates_v1_atomically_and_keeps_unknown_values_unknown() {
        let dir = TestDir::new("migrate");
        let path = dir.0.join("update.json");
        let confirmed = "a".repeat(64);
        fs::write(
            &path,
            format!(
                r#"{{
                    "schema": 1,
                    "last_confirmed": "{confirmed}",
                    "rollback_target": "{rollback}",
                    "quarantined": ["{quarantine}"],
                    "pending": {{
                        "id": "00000000-0000-0000-0000-000000000001",
                        "previous": "{confirmed}",
                        "candidate": "{candidate}",
                        "phase": "confirmed",
                        "was_running": true,
                        "start_attempted": true,
                        "rollback_target": null,
                        "preview": null,
                        "preview_exit": false
                    }},
                    "preview": {{
                        "schema": 1,
                        "pr": 7,
                        "tested_sha": "{}",
                        "scope": "managed",
                        "version": "0.1.4",
                        "build_id": "build",
                        "digest": "{preview}",
                        "anchor": null,
                        "anchor_channel": null,
                        "previous_preview": null,
                        "entered_at": 1,
                        "expires": 9999999999
                    }},
                    "last_result": "v1",
                    "last_error": null
                }}"#,
                "b".repeat(40),
                rollback = "c".repeat(64),
                quarantine = "d".repeat(64),
                candidate = confirmed.clone(),
                preview = "f".repeat(64),
            ),
        )
        .expect("seed v1");

        let store = StateStore::new(&path);
        let state = store.read().expect("migrate");
        assert_eq!(state.schema, 2);
        assert_eq!(
            state.confirmed_generation(),
            Some(&GenerationId::new(confirmed).expect("generation"))
        );
        assert_eq!(
            state.confirmed.as_ref().expect("confirmed").selection,
            Selection::Unknown
        );
        assert_eq!(
            state.rollback_target,
            Some(GenerationId::new("c".repeat(64)).expect("generation"))
        );
        assert!(state.host.is_none());
        assert!(state.preview.as_ref().expect("preview").anchor.is_none());
        assert_eq!(
            state.last_result.as_deref(),
            Some("migrated confirmed transaction 00000000-0000-0000-0000-000000000001")
        );
        assert!(
            path.with_extension("v1.bak").is_file(),
            "a v1 backup must be written"
        );
        let second = store.read().expect("idempotent");
        assert_eq!(second, state);
    }

    fn seed_v1_pending(
        dir: &TestDir,
        phase: &str,
        previous: &GenerationId,
        candidate: &GenerationId,
        last_confirmed: Option<&GenerationId>,
        current: Option<&GenerationId>,
    ) -> std::path::PathBuf {
        let path = dir.0.join("state/update.json");
        fs::create_dir_all(path.parent().expect("state")).expect("state dir");
        let last = last_confirmed.map_or_else(|| "null".to_owned(), |value| format!("\"{value}\""));
        fs::write(
            &path,
            format!(
                r#"{{
                    "schema": 1,
                    "last_confirmed": {last},
                    "rollback_target": null,
                    "quarantined": [],
                    "pending": {{
                        "id": "00000000-0000-0000-0000-000000000002",
                        "previous": "{previous}",
                        "candidate": "{candidate}",
                        "phase": "{phase}",
                        "was_running": true,
                        "start_attempted": true,
                        "rollback_target": null,
                        "preview": null,
                        "preview_exit": false
                    }},
                    "preview": null,
                    "last_result": null,
                    "last_error": null
                }}"#
            ),
        )
        .expect("seed v1");
        if let Some(current) = current {
            fs::write(dir.0.join("current"), format!("{current}\n")).expect("current");
        }
        path
    }

    #[test]
    fn v1_migration_reconciles_a_switched_pending_transaction() {
        let dir = TestDir::new("migrate-switched");
        let previous = generation_id('a');
        let candidate = generation_id('b');
        let path = seed_v1_pending(
            &dir,
            "switched",
            &previous,
            &candidate,
            Some(&previous),
            Some(&candidate),
        );
        let state = StateStore::new(&path).read().expect("migrate");
        let pending = state
            .pending
            .as_ref()
            .expect("pending is reconciled, not dropped");
        assert_eq!(pending.candidate(), &candidate);
        assert_eq!(pending.phase, TransactionPhase::Switched);
        assert_eq!(state.confirmed_generation(), Some(&previous));
        assert!(
            state
                .last_result
                .as_deref()
                .is_some_and(|note| note.contains("reconciled v1 pending"))
        );
    }

    #[test]
    fn v1_migration_drops_a_pending_transaction_that_never_switched() {
        let dir = TestDir::new("migrate-prepared");
        let previous = generation_id('a');
        let candidate = generation_id('b');
        let path = seed_v1_pending(
            &dir,
            "prepared",
            &previous,
            &candidate,
            Some(&previous),
            Some(&previous),
        );
        let state = StateStore::new(&path).read().expect("migrate");
        assert!(state.pending.is_none());
        assert_eq!(state.confirmed_generation(), Some(&previous));
        assert!(
            state
                .last_result
                .as_deref()
                .is_some_and(|note| note.contains("was not active"))
        );
    }

    #[test]
    fn v1_migration_promotes_a_confirmed_candidate_without_a_pending_record() {
        let dir = TestDir::new("migrate-confirmed");
        let previous = generation_id('a');
        let candidate = generation_id('b');
        let path = seed_v1_pending(
            &dir,
            "confirmed",
            &previous,
            &candidate,
            Some(&candidate),
            Some(&candidate),
        );
        let state = StateStore::new(&path).read().expect("migrate");
        assert!(state.pending.is_none());
        assert_eq!(state.confirmed_generation(), Some(&candidate));
    }

    #[test]
    fn trust_state_roundtrips_and_defaults() {
        let dir = TestDir::new("trust");
        let store = TrustStateStore::new(dir.0.join("trust.json"));
        assert_eq!(store.read().expect("default"), TrustState::new());
        let state = TrustState {
            preview_sequence: 4,
            preview_root: Some("a".repeat(64)),
            trusted_time: Some(10),
            ..TrustState::new()
        };
        store.write(&state).expect("write");
        assert_eq!(store.read().expect("read"), state);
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
