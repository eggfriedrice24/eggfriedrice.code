//! The `Method` enum: every request a client can make, and the scope each one needs.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    AdminConfigReload, AdminLoginApiKey, AdminLoginOpenAi, AdminLogout, AdminProjectAdd,
    AdminProjectIcon, AdminProjectRemove, AdminProjectRename, AdminPushTest, AdminSandboxCheck,
    AdminStatus, ApprovalRespond, AttachmentDiscard, AttachmentPut, CallBackground, CommandId,
    ConversationCompact, ConversationContext, ConversationDelete, ConversationDiff,
    ConversationHistory, ConversationResume, ConversationSearch, ConversationSubscribe,
    ConversationSwitchPreview, ConversationsList, ConversationsRecent, ConversationsSearch,
    ConversationsWatch, DeviceEnroll, DeviceList, DevicePairConfirm, DevicePairStart, DeviceProve,
    DevicePushSet, DeviceRevoke, Hello, InputRespond, JobsList, JobsStop, LeaseReport, ModelsList,
    PresenceSet, ProjectsList, PromptSend, PromptWithdraw, ProviderWarm, PtyAttach, PtyResize,
    PtyWrite, QuestionRespond, SandboxExplain, SandboxSurfaceRespond, ScopeName, ShellInterrupt,
    ShellStatus, TurnInterrupt, TurnSteer, TurnUndo,
};

/// A request: the wire method name and its params.
///
/// On the wire this is the `method` and `params` members of a request frame, such as
/// `{"id": 1, "method": "conversations.list", "params": {}}`. `params` is always an
/// object, even for a method that takes nothing.
///
/// Deliberately not `#[non_exhaustive]`, unlike every other wire enum: the daemon matches
/// it exhaustively, so a new method cannot ship without a scope and a handler. The
/// matches in this file are exhaustive for the same reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "method", content = "params")]
pub enum Method {
    /// `hello`: the first request on every connection.
    #[serde(rename = "hello")]
    Hello(Hello),
    /// `conversations.list`: page through the conversations.
    #[serde(rename = "conversations.list")]
    ConversationsList(ConversationsList),
    /// `conversation.subscribe`: follow a conversation's events (streaming).
    #[serde(rename = "conversation.subscribe")]
    ConversationSubscribe(ConversationSubscribe),
    /// `conversation.history`: page backwards through a conversation's events.
    #[serde(rename = "conversation.history")]
    ConversationHistory(ConversationHistory),
    /// `prompt.send`: send a prompt.
    #[serde(rename = "prompt.send")]
    PromptSend(PromptSend),
    /// `turn.interrupt`: stop the running turn.
    #[serde(rename = "turn.interrupt")]
    TurnInterrupt(TurnInterrupt),
    /// `turn.steer`: add guidance to the running turn.
    #[serde(rename = "turn.steer")]
    TurnSteer(TurnSteer),
    /// `approval.respond`: answer an approval request.
    #[serde(rename = "approval.respond")]
    ApprovalRespond(ApprovalRespond),
    /// `pty.attach`: watch a PTY (streaming).
    #[serde(rename = "pty.attach")]
    PtyAttach(PtyAttach),
    /// `pty.write`: type into a PTY.
    #[serde(rename = "pty.write")]
    PtyWrite(PtyWrite),
    /// `pty.resize`: change a PTY's size.
    #[serde(rename = "pty.resize")]
    PtyResize(PtyResize),
    /// `input.respond`: send the line that the user typed to a running tool call that
    /// waits for input.
    #[serde(rename = "input.respond")]
    InputRespond(InputRespond),
    /// `lease.report`: say what the client is watching.
    #[serde(rename = "lease.report")]
    LeaseReport(LeaseReport),
    /// `models.list`: the models that a prompt may name, with their efforts.
    #[serde(rename = "models.list")]
    ModelsList(ModelsList),
    /// `projects.list`: the registered projects.
    #[serde(rename = "projects.list")]
    ProjectsList(ProjectsList),
    /// `admin.project_add`: register a project (Unix socket only).
    #[serde(rename = "admin.project_add")]
    AdminProjectAdd(AdminProjectAdd),
    /// `admin.project_remove`: take a project out of the registry (Unix socket only).
    #[serde(rename = "admin.project_remove")]
    AdminProjectRemove(AdminProjectRemove),
    /// `admin.status`: the daemon's health (Unix socket only).
    #[serde(rename = "admin.status")]
    AdminStatus(AdminStatus),
    /// `admin.config_reload`: read the config file again now (Unix socket only).
    #[serde(rename = "admin.config_reload")]
    AdminConfigReload(AdminConfigReload),
    /// `admin.login_openai`: log in to the OpenAI subscription (streaming, Unix socket
    /// only).
    #[serde(rename = "admin.login_openai")]
    AdminLoginOpenAi(AdminLoginOpenAi),
    /// `admin.login_api_key`: store an API key for a provider (Unix socket only).
    #[serde(rename = "admin.login_api_key")]
    AdminLoginApiKey(AdminLoginApiKey),
    /// `admin.logout`: forget the credentials of a provider (Unix socket only).
    #[serde(rename = "admin.logout")]
    AdminLogout(AdminLogout),
    /// `sandbox.explain`: what the `auto` sandbox does with one path.
    #[serde(rename = "sandbox.explain")]
    SandboxExplain(SandboxExplain),
    /// `sandbox.surface_respond`: answer the question about a quarantined git setting.
    #[serde(rename = "sandbox.surface_respond")]
    SandboxSurfaceRespond(SandboxSurfaceRespond),
    /// `admin.sandbox_check`: run the sandbox probe now (Unix socket only).
    #[serde(rename = "admin.sandbox_check")]
    AdminSandboxCheck(AdminSandboxCheck),
    /// `conversation.diff`: what a turn changed in files.
    #[serde(rename = "conversation.diff")]
    ConversationDiff(ConversationDiff),
    /// `prompt.withdraw`: take back a prompt that waits in the queue.
    #[serde(rename = "prompt.withdraw")]
    PromptWithdraw(PromptWithdraw),
    /// `conversation.compact`: compact a conversation's context now.
    #[serde(rename = "conversation.compact")]
    ConversationCompact(ConversationCompact),
    /// `presence.set`: say that the user is away from a conversation, or back.
    #[serde(rename = "presence.set")]
    PresenceSet(PresenceSet),
    /// `turn.undo`: take back the file and ref changes of a turn.
    #[serde(rename = "turn.undo")]
    TurnUndo(TurnUndo),
    /// `jobs.list`: the background jobs of one conversation or of all of them.
    #[serde(rename = "jobs.list")]
    JobsList(JobsList),
    /// `jobs.stop`: stop one background job.
    #[serde(rename = "jobs.stop")]
    JobsStop(JobsStop),
    /// `conversation.context`: what fills the model's context of a conversation.
    #[serde(rename = "conversation.context")]
    ConversationContext(ConversationContext),
    /// `conversations.recent`: the recent conversations, the ones of a scope first.
    #[serde(rename = "conversations.recent")]
    ConversationsRecent(ConversationsRecent),
    /// `conversation.resume`: make a conversation this terminal's conversation again.
    #[serde(rename = "conversation.resume")]
    ConversationResume(ConversationResume),
    /// `shell.interrupt`: stop the command that a `shell` call left running in the
    /// hidden shell, or close that shell.
    #[serde(rename = "shell.interrupt")]
    ShellInterrupt(ShellInterrupt),
    /// `shell.status`: the command that holds the hidden shell, if any.
    #[serde(rename = "shell.status")]
    ShellStatus(ShellStatus),
    /// `call.background`: move the running `shell` call of a turn into a background
    /// job.
    #[serde(rename = "call.background")]
    CallBackground(CallBackground),
    /// `conversations.search`: the conversations whose titles or text match some
    /// words, best first.
    #[serde(rename = "conversations.search")]
    ConversationsSearch(ConversationsSearch),
    /// `conversation.search`: the places in one conversation that match some words.
    #[serde(rename = "conversation.search")]
    ConversationSearch(ConversationSearch),
    /// `conversation.delete`: delete a conversation and everything that efr keeps of
    /// it.
    #[serde(rename = "conversation.delete")]
    ConversationDelete(ConversationDelete),
    /// `device.pair_start`: open a pairing for a new device (streaming, Unix socket
    /// only).
    #[serde(rename = "device.pair_start")]
    DevicePairStart(DevicePairStart),
    /// `device.pair_confirm`: say yes or no to a phone that wants to pair (Unix socket
    /// only).
    #[serde(rename = "device.pair_confirm")]
    DevicePairConfirm(DevicePairConfirm),
    /// `device.enroll`: a phone sends the token of a pairing and its public key
    /// (tailnet listener only, before the proof).
    #[serde(rename = "device.enroll")]
    DeviceEnroll(DeviceEnroll),
    /// `device.prove`: a device proves that it holds its key (tailnet listener only).
    #[serde(rename = "device.prove")]
    DeviceProve(DeviceProve),
    /// `device.list`: the enrolled devices (Unix socket only).
    #[serde(rename = "device.list")]
    DeviceList(DeviceList),
    /// `device.revoke`: take a device's right to connect away (Unix socket only).
    #[serde(rename = "device.revoke")]
    DeviceRevoke(DeviceRevoke),
    /// `conversations.watch`: the recent conversations of the machine, then each
    /// change of what a list shows of one (streaming).
    #[serde(rename = "conversations.watch")]
    ConversationsWatch(ConversationsWatch),
    /// `provider.warm`: make the connection of a terminal's next prompt ready while the
    /// user types it.
    #[serde(rename = "provider.warm")]
    ProviderWarm(ProviderWarm),
    /// `conversation.switch_preview`: what a switch of the model or the account of a
    /// conversation would cost its next turn.
    #[serde(rename = "conversation.switch_preview")]
    ConversationSwitchPreview(ConversationSwitchPreview),
    /// `question.respond`: answer the model's question.
    #[serde(rename = "question.respond")]
    QuestionRespond(QuestionRespond),
    /// `attachment.put`: upload one chunk of a file that a prompt will name.
    #[serde(rename = "attachment.put")]
    AttachmentPut(AttachmentPut),
    /// `attachment.discard`: drop an upload that no prompt will name.
    #[serde(rename = "attachment.discard")]
    AttachmentDiscard(AttachmentDiscard),
    /// `device.push_set`: set or remove the push token of the device of the proof
    /// (tailnet listener only).
    #[serde(rename = "device.push_set")]
    DevicePushSet(DevicePushSet),
    /// `admin.push_test`: send a test notice to each phone with push on (Unix socket
    /// only).
    #[serde(rename = "admin.push_test")]
    AdminPushTest(AdminPushTest),
    /// `admin.project_rename`: give a registered project a new name (Unix socket only).
    #[serde(rename = "admin.project_rename")]
    AdminProjectRename(AdminProjectRename),
    /// `admin.project_icon`: give a registered project an icon, or take it away (Unix
    /// socket only).
    #[serde(rename = "admin.project_icon")]
    AdminProjectIcon(AdminProjectIcon),
}

impl Method {
    /// The wire name, such as `conversation.subscribe`. The daemon's receipts and log
    /// spans use it.
    pub const fn name(&self) -> &'static str {
        match self {
            Method::Hello(_) => "hello",
            Method::ConversationsList(_) => "conversations.list",
            Method::ConversationSubscribe(_) => "conversation.subscribe",
            Method::ConversationHistory(_) => "conversation.history",
            Method::PromptSend(_) => "prompt.send",
            Method::TurnInterrupt(_) => "turn.interrupt",
            Method::TurnSteer(_) => "turn.steer",
            Method::ApprovalRespond(_) => "approval.respond",
            Method::PtyAttach(_) => "pty.attach",
            Method::PtyWrite(_) => "pty.write",
            Method::PtyResize(_) => "pty.resize",
            Method::InputRespond(_) => "input.respond",
            Method::LeaseReport(_) => "lease.report",
            Method::ModelsList(_) => "models.list",
            Method::ProjectsList(_) => "projects.list",
            Method::AdminProjectAdd(_) => "admin.project_add",
            Method::AdminProjectRemove(_) => "admin.project_remove",
            Method::AdminStatus(_) => "admin.status",
            Method::AdminConfigReload(_) => "admin.config_reload",
            Method::AdminLoginOpenAi(_) => "admin.login_openai",
            Method::AdminLoginApiKey(_) => "admin.login_api_key",
            Method::AdminLogout(_) => "admin.logout",
            Method::SandboxExplain(_) => "sandbox.explain",
            Method::SandboxSurfaceRespond(_) => "sandbox.surface_respond",
            Method::AdminSandboxCheck(_) => "admin.sandbox_check",
            Method::ConversationDiff(_) => "conversation.diff",
            Method::PromptWithdraw(_) => "prompt.withdraw",
            Method::ConversationCompact(_) => "conversation.compact",
            Method::PresenceSet(_) => "presence.set",
            Method::TurnUndo(_) => "turn.undo",
            Method::JobsList(_) => "jobs.list",
            Method::JobsStop(_) => "jobs.stop",
            Method::ConversationContext(_) => "conversation.context",
            Method::ConversationsRecent(_) => "conversations.recent",
            Method::ConversationResume(_) => "conversation.resume",
            Method::ShellInterrupt(_) => "shell.interrupt",
            Method::ShellStatus(_) => "shell.status",
            Method::CallBackground(_) => "call.background",
            Method::ConversationsSearch(_) => "conversations.search",
            Method::ConversationSearch(_) => "conversation.search",
            Method::ConversationDelete(_) => "conversation.delete",
            Method::DevicePairStart(_) => "device.pair_start",
            Method::DevicePairConfirm(_) => "device.pair_confirm",
            Method::DeviceEnroll(_) => "device.enroll",
            Method::DeviceProve(_) => "device.prove",
            Method::DeviceList(_) => "device.list",
            Method::DeviceRevoke(_) => "device.revoke",
            Method::ConversationsWatch(_) => "conversations.watch",
            Method::ProviderWarm(_) => "provider.warm",
            Method::ConversationSwitchPreview(_) => "conversation.switch_preview",
            Method::QuestionRespond(_) => "question.respond",
            Method::AttachmentPut(_) => "attachment.put",
            Method::AttachmentDiscard(_) => "attachment.discard",
            Method::DevicePushSet(_) => "device.push_set",
            Method::AdminPushTest(_) => "admin.push_test",
            Method::AdminProjectRename(_) => "admin.project_rename",
            Method::AdminProjectIcon(_) => "admin.project_icon",
        }
    }

    /// The command id of a write, which the daemon keeps a receipt for so that a retry
    /// returns the first result. `None` for reads and for PTY input and answers, which
    /// are not retried.
    pub const fn command_id(&self) -> Option<CommandId> {
        match self {
            Method::PromptSend(params) => Some(params.command_id),
            Method::TurnInterrupt(params) => Some(params.command_id),
            Method::TurnSteer(params) => Some(params.command_id),
            Method::ApprovalRespond(params) => Some(params.command_id),
            Method::SandboxSurfaceRespond(params) => Some(params.command_id),
            Method::PromptWithdraw(params) => Some(params.command_id),
            Method::ConversationCompact(params) => Some(params.command_id),
            Method::PresenceSet(params) => Some(params.command_id),
            Method::TurnUndo(params) => Some(params.command_id),
            Method::JobsStop(params) => Some(params.command_id),
            Method::ConversationResume(params) => Some(params.command_id),
            Method::ShellInterrupt(params) => Some(params.command_id),
            Method::CallBackground(params) => Some(params.command_id),
            Method::ConversationDelete(params) => Some(params.command_id),
            Method::QuestionRespond(params) => Some(params.command_id),
            Method::Hello(_)
            | Method::ConversationsList(_)
            | Method::ConversationSubscribe(_)
            | Method::ConversationHistory(_)
            | Method::PtyAttach(_)
            | Method::PtyWrite(_)
            | Method::PtyResize(_)
            | Method::InputRespond(_)
            | Method::LeaseReport(_)
            | Method::ModelsList(_)
            | Method::ProjectsList(_)
            | Method::AdminProjectAdd(_)
            | Method::AdminProjectRemove(_)
            | Method::AdminStatus(_)
            | Method::AdminConfigReload(_)
            | Method::AdminLoginOpenAi(_)
            | Method::AdminLoginApiKey(_)
            | Method::AdminLogout(_)
            | Method::SandboxExplain(_)
            | Method::AdminSandboxCheck(_)
            | Method::ConversationDiff(_)
            | Method::JobsList(_)
            | Method::ConversationContext(_)
            | Method::ConversationsRecent(_)
            | Method::ShellStatus(_)
            | Method::ConversationsSearch(_)
            | Method::ConversationSearch(_)
            | Method::DevicePairStart(_)
            | Method::DevicePairConfirm(_)
            | Method::DeviceEnroll(_)
            | Method::DeviceProve(_)
            | Method::DeviceList(_)
            | Method::DeviceRevoke(_)
            | Method::ConversationsWatch(_)
            | Method::ProviderWarm(_)
            | Method::ConversationSwitchPreview(_)
            | Method::AdminPushTest(_)
            | Method::AdminProjectRename(_)
            | Method::AdminProjectIcon(_)
            // NOTE: a repeat of a put, a discard or a push token writes what efrd has
            // already, so they need no receipt.
            | Method::AttachmentPut(_)
            | Method::AttachmentDiscard(_)
            | Method::DevicePushSet(_) => None,
        }
    }

    /// True for a streaming method, which may send many items. A unary method sends
    /// exactly one.
    pub const fn is_stream(&self) -> bool {
        match self {
            Method::ConversationSubscribe(_)
            | Method::PtyAttach(_)
            | Method::AdminLoginOpenAi(_)
            | Method::DevicePairStart(_)
            | Method::ConversationsWatch(_) => true,
            Method::Hello(_)
            | Method::ConversationsList(_)
            | Method::ConversationHistory(_)
            | Method::PromptSend(_)
            | Method::TurnInterrupt(_)
            | Method::TurnSteer(_)
            | Method::ApprovalRespond(_)
            | Method::PtyWrite(_)
            | Method::PtyResize(_)
            | Method::InputRespond(_)
            | Method::LeaseReport(_)
            | Method::ModelsList(_)
            | Method::ProjectsList(_)
            | Method::AdminProjectAdd(_)
            | Method::AdminProjectRemove(_)
            | Method::AdminStatus(_)
            | Method::AdminConfigReload(_)
            | Method::AdminLoginApiKey(_)
            | Method::AdminLogout(_)
            | Method::SandboxExplain(_)
            | Method::SandboxSurfaceRespond(_)
            | Method::AdminSandboxCheck(_)
            | Method::ConversationDiff(_)
            | Method::PromptWithdraw(_)
            | Method::ConversationCompact(_)
            | Method::PresenceSet(_)
            | Method::TurnUndo(_)
            | Method::JobsList(_)
            | Method::JobsStop(_)
            | Method::ConversationContext(_)
            | Method::ConversationsRecent(_)
            | Method::ConversationResume(_)
            | Method::ShellInterrupt(_)
            | Method::ShellStatus(_)
            | Method::CallBackground(_)
            | Method::ConversationsSearch(_)
            | Method::ConversationSearch(_)
            | Method::ConversationDelete(_)
            | Method::DevicePairConfirm(_)
            | Method::DeviceEnroll(_)
            | Method::DeviceProve(_)
            | Method::DeviceList(_)
            | Method::DeviceRevoke(_)
            | Method::ProviderWarm(_)
            | Method::ConversationSwitchPreview(_)
            | Method::QuestionRespond(_)
            | Method::AttachmentPut(_)
            | Method::AttachmentDiscard(_)
            | Method::DevicePushSet(_)
            | Method::AdminPushTest(_)
            | Method::AdminProjectRename(_)
            | Method::AdminProjectIcon(_) => false,
        }
    }
}

impl ScopeName {
    /// The scope that a connection needs to call `method`.
    ///
    /// `hello`, `lease.report`, `models.list`, `projects.list`, `sandbox.explain`,
    /// `conversation.diff`, `jobs.list`, `conversation.context`,
    /// `conversations.recent`, `conversations.watch`, `shell.status`,
    /// `conversations.search` and `conversation.search` need only `read`, which every connection holds. Adding or
    /// removing a project changes what the `auto` mode trusts, so it needs `admin`, which
    /// a phone never holds; a new name or icon changes the same file, so it needs `admin` too. The daemon also refuses the two search methods to a peer
    /// that is not the user's: a search reads the text of every conversation.
    /// `device.enroll` and `device.prove` need only `read`, because a remote connection
    /// calls them before it holds any other scope; the daemon refuses them on the Unix
    /// socket. The pairing, the list and the revoke of devices need `admin`.
    /// `device.push_set` needs only `read`: it changes only what the device of the
    /// proof gets. An upload needs `operate`, as the prompt that names it does.
    pub const fn for_method(method: &Method) -> ScopeName {
        match method {
            Method::Hello(_)
            | Method::ConversationsList(_)
            | Method::ConversationSubscribe(_)
            | Method::ConversationHistory(_)
            | Method::LeaseReport(_)
            | Method::ModelsList(_)
            | Method::ProjectsList(_)
            | Method::SandboxExplain(_)
            | Method::ConversationDiff(_)
            | Method::JobsList(_)
            | Method::ConversationContext(_)
            | Method::ConversationsRecent(_)
            | Method::ShellStatus(_)
            | Method::ConversationsSearch(_)
            | Method::ConversationSearch(_)
            | Method::DeviceEnroll(_)
            | Method::DeviceProve(_)
            | Method::DevicePushSet(_)
            | Method::ConversationsWatch(_) => ScopeName::Read,
            Method::PromptSend(_)
            | Method::PromptWithdraw(_)
            | Method::ConversationCompact(_)
            | Method::TurnInterrupt(_)
            | Method::TurnSteer(_)
            | Method::PresenceSet(_)
            | Method::TurnUndo(_)
            | Method::JobsStop(_)
            | Method::ConversationResume(_)
            | Method::ProviderWarm(_)
            // NOTE: it changes nothing, but it answers for the next prompt, so it needs
            // the scope of a prompt.
            | Method::ConversationSwitchPreview(_)
            // NOTE: an answer to the model's question is information for the model, not
            // a permission, so it needs the scope of a steer, not `approve`.
            | Method::QuestionRespond(_)
            | Method::AttachmentPut(_)
            | Method::AttachmentDiscard(_) => ScopeName::Operate,
            // A quarantine question is answered like an approval, by the user.
            Method::ApprovalRespond(_) | Method::SandboxSurfaceRespond(_) => ScopeName::Approve,
            // An answer is typed into a PTY, so it needs the scope that `pty.write` needs.
            // A stop of a command left in the hidden shell signals what runs on that
            // PTY, so it needs the same scope, which a phone never holds. A move of a
            // running call to the background is a person's act at their own terminal,
            // so it needs that scope too. A delete removes the record that undo and the
            // reviewer read and cannot be taken back, so it needs that scope as well.
            Method::PtyAttach(_)
            | Method::PtyWrite(_)
            | Method::PtyResize(_)
            | Method::InputRespond(_)
            | Method::ShellInterrupt(_)
            | Method::CallBackground(_)
            | Method::ConversationDelete(_) => ScopeName::Terminal,
            Method::AdminProjectAdd(_)
            | Method::AdminProjectRemove(_)
            | Method::AdminStatus(_)
            | Method::AdminConfigReload(_)
            | Method::AdminLoginOpenAi(_)
            | Method::AdminLoginApiKey(_)
            | Method::AdminLogout(_)
            | Method::AdminSandboxCheck(_)
            | Method::DevicePairStart(_)
            | Method::DevicePairConfirm(_)
            | Method::DeviceList(_)
            | Method::DeviceRevoke(_)
            | Method::AdminPushTest(_)
            | Method::AdminProjectRename(_)
            | Method::AdminProjectIcon(_) => ScopeName::Admin,
        }
    }
}

#[cfg(test)]
mod tests;
