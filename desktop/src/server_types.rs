// Fichier généré par `bun scripts/desktopTypes.ts` à partir de `domain/*.ts`, seul propriétaire de ces
// formes : ne pas le modifier à la main. `tests/unit/desktopTypes.test.ts` échoue s'il est périmé.
// Plus de dix types publics, par exception : il suit le contrat du serveur, forme pour forme.

use serde::{Deserialize, Serialize};

/// `domain/apiContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiErrorBody {
    pub detail: ApiErrorBodyDetail,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiErrorBodyDetail {
    pub code: ApiErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sso_url: Option<String>,
}

/// `domain/apiContract.ts`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiErrorCode {
    BadRequest,
    Unauthorized,
    Forbidden,
    ForbiddenOrigin,
    SsoRequired,
    NotFound,
    Unprocessable,
    RateLimited,
    Upstream,
    Internal,
    SecondFactorRequired,
    InvalidCode,
    CodeLocked,
    SetupRequired,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

/// `domain/apiContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionBody {
    pub user: SessionBodyUser,
    pub second_factor: SecondFactorState,
    pub expires_at: String,
    pub limits: SessionBodyLimits,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionBodyUser {
    pub login: String,
    pub avatar_url: String,
    pub role: AccountRole,
}

/// `domain/accountContract.ts`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountRole {
    Member,
    Admin,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

/// `domain/twoFactorContract.ts`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondFactorState {
    Setup,
    Verify,
    Verified,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionBodyLimits {
    pub dispatch_max_targets: u64,
    pub run_poll_min_seconds: u64,
    pub run_track_max_minutes: u64,
}

/// `domain/apiContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgsBody {
    pub orgs: Vec<OrgSummary>,
    pub install_url: Option<String>,
}

/// `domain/githubTypes.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgSummary {
    pub login: String,
    pub avatar_url: String,
    pub repository_selection: RepositorySelection,
}

/// `domain/githubTypes.ts`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RepositorySelection {
    All,
    Selected,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

/// `domain/apiContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReposBody {
    pub org: String,
    pub total_count: u64,
    pub truncated: bool,
    pub repos: Vec<RepoSummary>,
}

/// `domain/githubTypes.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoSummary {
    pub id: u64,
    pub owner: String,
    pub name: String,
    pub full_name: String,
    pub description: Option<String>,
    pub visibility: RepoVisibility,
    pub archived: bool,
    pub language: Option<String>,
    pub default_branch: String,
    pub pushed_at: Option<String>,
    pub html_url: String,
}

/// `domain/githubTypes.ts`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoVisibility {
    Public,
    Private,
    Internal,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

/// `domain/apiContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchesBody {
    pub default_branch: String,
    pub branches: Vec<BranchSummary>,
    pub truncated: bool,
}

/// `domain/githubTypes.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchSummary {
    pub name: String,
    pub committed_at: Option<String>,
    pub active: bool,
}

/// `domain/apiContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowsBody {
    pub branch: String,
    pub workflows: Vec<WorkflowSummary>,
}

/// `domain/githubTypes.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowSummary {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub state: WorkflowState,
    pub html_url: String,
    pub latest_run: Option<RunSummary>,
}

/// `domain/githubTypes.ts`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowState {
    Active,
    Deleted,
    DisabledFork,
    DisabledInactivity,
    DisabledManually,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

/// `domain/githubTypes.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub id: u64,
    pub workflow_id: u64,
    pub branch: Option<String>,
    pub event: String,
    pub status: RunStatus,
    pub conclusion: Option<RunConclusion>,
    pub html_url: String,
    pub created_at: String,
    pub started_at: Option<String>,
    pub updated_at: String,
}

/// `domain/githubTypes.ts`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    InProgress,
    Completed,
    Waiting,
    Requested,
    Pending,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

/// `domain/githubTypes.ts`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunConclusion {
    Success,
    Failure,
    Cancelled,
    Skipped,
    TimedOut,
    ActionRequired,
    Neutral,
    Stale,
    StartupFailure,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

/// `domain/apiContract.ts`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginErrorCode {
    Expired,
    Denied,
    Github,
    Config,
    Unavailable,
    Ended,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

/// `domain/dispatchContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchRequestBody {
    pub targets: Vec<DispatchTarget>,
}

/// `domain/dispatchContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchTarget {
    pub owner: String,
    pub repo: String,
    pub workflow_id: u64,
    pub r#ref: String,
}

/// `domain/dispatchContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchBody {
    pub outcomes: Vec<DispatchOutcome>,
}

/// `domain/dispatchContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DispatchOutcome {
    Dispatched(DispatchOutcomeDispatched),
    Rejected(DispatchOutcomeRejected),
    NotAttempted(DispatchOutcomeNotAttempted),
    Unknown(DispatchOutcomeUnknown),
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchOutcomeDispatched {
    pub target: DispatchTarget,
    pub run_id: Option<u64>,
    pub html_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchOutcomeRejected {
    pub target: DispatchTarget,
    pub code: DispatchRejection,
}

/// `domain/dispatchContract.ts`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DispatchRejection {
    NoDispatchTrigger,
    MissingInputs,
    RefNotFound,
    NotFound,
    Forbidden,
    SsoRequired,
    Unprocessable,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchOutcomeNotAttempted {
    pub target: DispatchTarget,
    pub code: DispatchOutcomeNotAttemptedCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DispatchOutcomeNotAttemptedCode {
    RateLimited,
    Unauthorized,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DispatchOutcomeUnknown {
    pub target: DispatchTarget,
    pub code: DispatchOutcomeUnknownCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DispatchOutcomeUnknownCode {
    Timeout,
    Upstream,
    /// Une valeur plus récente que cette version de l'application.
    #[serde(other)]
    Unrecognized,
}

/// `domain/dispatchContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunsBody {
    pub runs: Vec<RunSummary>,
}

/// `domain/twoFactorContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum VerifyRequest {
    Code(VerifyRequestCode),
    RecoveryCode(VerifyRequestRecoveryCode),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyRequestCode {
    pub code: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyRequestRecoveryCode {
    pub recovery_code: String,
}

/// `domain/desktopContract.ts`
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSessionRequest {
    pub code: String,
    pub verifier: String,
}

/// `domain/desktopContract.ts`
pub const DESKTOP_RETURN_PATH: &str = "/signed-in";
