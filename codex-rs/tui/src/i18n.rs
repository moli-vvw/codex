use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::OnceLock;

use codex_utils_home_dir::find_codex_home;
#[path = "i18n_ui_tables.rs"]
mod ui_tables;
use ratatui::text::Line;
use ratatui::text::Span;
use fluent_bundle::FluentArgs;
use fluent_bundle::FluentResource;
use fluent_bundle::concurrent::FluentBundle;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use strum::IntoEnumIterator;
use unic_langid::LanguageIdentifier;

use crate::slash_command::SlashCommand;

const UI_LANGUAGE_FILE: &str = "ui-language";

// The runtime locale is fixed at startup. Cache static labels at each call site
// so upstream APIs that accept static text can participate in Fluent localization.
macro_rules! tr {
    ($key:literal, $english:literal) => {{
        static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        TEXT.get_or_init(|| $crate::i18n::global().text($key, None, || $english.to_string()))
            .as_str()
    }};
}
pub(crate) use tr;

macro_rules! tr_format {
    ($key:literal, $english:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        $(let $name = &$value;)+
        let mut args = fluent_bundle::FluentArgs::new();
        $(args.set(stringify!($name), $name.to_string());)+
        $crate::i18n::global().text($key, Some(&args), || format!($english, $($name = $name),+))
    }};
}
pub(crate) use tr_format;

mod language_pack;

pub(crate) use language_pack::discover_language_packs;
use language_pack::is_english_locale;
pub(crate) use language_pack::language_pack_root;
use language_pack::resolve_language_pack;

#[cfg(test)]
#[path = "i18n_tests.rs"]
mod tests;

pub(crate) struct Localizer {
    locale: Option<LanguageIdentifier>,
    bundle: Option<FluentBundle<FluentResource>>,
}

impl Localizer {
    pub(crate) fn english() -> Self {
        Self {
            locale: None,
            bundle: None,
        }
    }

    pub(crate) fn from_ftl(locale: &str, source: &str) -> Self {
        let Ok(locale) = locale.parse::<LanguageIdentifier>() else {
            return Self::english();
        };
        let Ok(resource) = FluentResource::try_new(source.to_string()) else {
            return Self::english();
        };
        let mut bundle = FluentBundle::new_concurrent(vec![locale.clone()]);
        bundle.set_use_isolating(false);
        if bundle.add_resource(resource).is_err() {
            return Self::english();
        }
        Self {
            locale: Some(locale),
            bundle: Some(bundle),
        }
    }

    pub(crate) fn from_runtime() -> Self {
        let Ok(codex_home) = find_codex_home() else {
            return Self::english();
        };
        let requested_locale = std::env::var("CODEX_UI_LANGUAGE")
            .ok()
            .or_else(|| {
                fs::read_to_string(language_preference_path(&codex_home))
                    .ok()
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
            })
            .unwrap_or_else(|| "en".to_string());
        let root = language_pack_root(&codex_home);
        Self::from_language_pack_root(&requested_locale, &root)
    }

    pub(crate) fn from_language_pack_root(requested_locale: &str, root: &Path) -> Self {
        if is_english_locale(requested_locale) {
            return Self::english();
        }
        let fallback_locale = requested_locale.parse().ok();
        let Ok(candidates) = discover_language_packs(root) else {
            return Self {
                locale: fallback_locale,
                bundle: None,
            };
        };
        let Some(candidate) = resolve_language_pack(requested_locale, &candidates) else {
            return Self {
                locale: fallback_locale,
                bundle: None,
            };
        };
        let Some(source) = candidate.source.as_deref() else {
            return Self {
                locale: fallback_locale,
                bundle: None,
            };
        };
        let mut loaded = Self::from_ftl(&candidate.locale, source);
        if loaded.locale.is_none() {
            loaded.locale = fallback_locale;
        }
        loaded
    }

    pub(crate) fn text<F>(&self, key: &str, args: Option<&FluentArgs>, english: F) -> String
    where
        F: FnOnce() -> String,
    {
        let Some(bundle) = self.bundle.as_ref() else {
            return tr_ui(&english());
        };
        let Some(message) = bundle.get_message(key) else {
            return tr_ui(&english());
        };
        let Some(pattern) = message.value() else {
            return tr_ui(&english());
        };
        let mut errors = Vec::new();
        let value = bundle.format_pattern(pattern, args, &mut errors);
        if !errors.is_empty() || value.trim().is_empty() {
            return tr_ui(&english());
        }
        value.into_owned()
    }

    pub(crate) fn text_with_string_arg<F>(
        &self,
        key: &str,
        arg_name: &str,
        arg_value: impl Into<String>,
        english: F,
    ) -> String
    where
        F: FnOnce() -> String,
    {
        let mut args = FluentArgs::new();
        args.set(arg_name, arg_value.into());
        self.text(key, Some(&args), english)
    }
}

fn language_preference_path(codex_home: &Path) -> PathBuf {
    codex_home.join(UI_LANGUAGE_FILE)
}

#[cfg(test)]
fn normalized_language(input: &str) -> Option<String> {
    language_pack::normalized_requested_locale(input)
}

pub(crate) fn active_locale() -> String {
    global()
        .locale
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| "en".to_string())
}

pub(crate) fn save_language_preference(codex_home: &Path, input: &str) -> Result<String, String> {
    let root = language_pack_root(codex_home);
    save_language_preference_with_root(codex_home, input, &root)
}

fn save_language_preference_with_root(
    codex_home: &Path,
    input: &str,
    root: &Path,
) -> Result<String, String> {
    let localizer = global();
    let candidates = discover_language_packs(root)?;
    let locale = if is_english_locale(input) {
        "en".to_string()
    } else if let Some(candidate) = resolve_language_pack(input, &candidates) {
        candidate.locale.clone()
    } else {
        let mut args = FluentArgs::new();
        args.set("locale", input.trim());
        return Err(localizer.text("language-unsupported", Some(&args), || {
            format!(
                "Language {} is not installed or compatible. Use /language to see available options.",
                input.trim()
            )
        }));
    };
    fs::create_dir_all(codex_home)
        .map_err(|error| format!("Could not create CODEX_HOME: {error}"))?;
    fs::write(language_preference_path(codex_home), format!("{locale}\n"))
        .map_err(|error| format!("Could not save language preference: {error}"))?;
    let mut args = FluentArgs::new();
    args.set("locale", locale.as_str());
    Ok(localizer.text("language-saved", Some(&args), || {
        format!("Selected {locale}; restart Codex to apply.")
    }))
}

impl Default for Localizer {
    fn default() -> Self {
        Self::english()
    }
}

pub(crate) fn global() -> &'static Localizer {
    static LOCALIZER: OnceLock<Localizer> = OnceLock::new();
    LOCALIZER.get_or_init(|| {
        ratatui_core::ui_hook::set_ui_text_hook(ratatui_ui_text_hook);
        Localizer::from_runtime()
    })
}

pub(super) fn self_check_json(localizer: &Localizer) -> String {
    let mut duration_args = FluentArgs::new();
    duration_args.set("duration", "7m 57s");

    let mut messages = Map::new();
    for (id, key, english) in [
        (
            "tui.status-line.setup.use-theme-colors",
            "status-line-use-theme-colors",
            "Use theme colors",
        ),
        (
            "tui.status-line.setup.apply-theme-colors",
            "status-line-apply-theme-colors",
            "Apply colors from the active /theme",
        ),
        (
            "tui.status-line.setup.configure-title",
            "status-line-configure-title",
            "Configure Status Line",
        ),
        (
            "tui.status-line.setup.select-items-description",
            "status-line-select-items-description",
            "Select which items to display in the status line.",
        ),
        (
            "tui.onboarding.auth.paid-plan-intro",
            "onboarding-paid-plan-intro",
            "Sign in with ChatGPT to use Codex as part of your paid plan",
        ),
        (
            "tui.onboarding.auth.api-key-billing-intro",
            "onboarding-api-key-billing-intro",
            "or connect an API key for usage-based billing",
        ),
        (
            "tui.onboarding.auth.sign-in-chatgpt",
            "onboarding-sign-in-chatgpt",
            "Sign in with ChatGPT",
        ),
        (
            "tui.onboarding.auth.provide-api-key",
            "onboarding-provide-api-key",
            "Provide your own API key",
        ),
        (
            "tui.onboarding.auth.pay-for-usage",
            "onboarding-pay-for-usage",
            "Pay for what you use",
        ),
        (
            "tui.onboarding.auth.api-key-disabled-workspace",
            "onboarding-api-key-disabled-workspace",
            "  API key login is disabled by this workspace. Sign in with ChatGPT to continue.",
        ),
    ] {
        messages.insert(
            id.to_string(),
            Value::String(localizer.text(key, None, || english.to_string())),
        );
    }

    for (id, key, english) in [
        (
            "tui.status-card.model-label",
            "status-card-model-label",
            "Model",
        ),
        (
            "tui.status-card.directory-label",
            "status-card-directory-label",
            "Directory",
        ),
        (
            "tui.status-card.permissions-label",
            "status-card-permissions-label",
            "Permissions",
        ),
        (
            "tui.status-card.agents-label",
            "status-card-agents-label",
            "Agents.md",
        ),
        (
            "tui.status-card.model-provider-label",
            "status-card-model-provider-label",
            "Model provider",
        ),
        (
            "tui.status-card.account-label",
            "status-card-account-label",
            "Account",
        ),
        (
            "tui.status-card.thread-name-label",
            "status-card-thread-name-label",
            "Thread name",
        ),
        (
            "tui.status-card.session-label",
            "status-card-session-label",
            "Session",
        ),
        (
            "tui.status-card.forked-from-label",
            "status-card-forked-from-label",
            "Forked from",
        ),
        (
            "tui.status-card.collaboration-mode-label",
            "status-card-collaboration-mode-label",
            "Collaboration mode",
        ),
        (
            "tui.status-card.token-usage-label",
            "status-card-token-usage-label",
            "Token usage",
        ),
        (
            "tui.status-card.context-window-label",
            "status-card-context-window-label",
            "Context window",
        ),
        (
            "tui.status-card.remote-label",
            "status-card-remote-label",
            "Remote",
        ),
        (
            "tui.status-card.limits-label",
            "status-card-limits-label",
            "Limits",
        ),
        (
            "tui.status-card.warning-label",
            "status-card-warning-label",
            "Warning",
        ),
        (
            "tui.status-card.limits-unavailable",
            "status-card-limits-unavailable",
            "not available for this account",
        ),
        (
            "tui.status-card.limits-stale-run-status",
            "status-card-limits-stale-run-status",
            "limits may be stale - run /status again shortly.",
        ),
        (
            "tui.status-card.limits-stale-new-turn",
            "status-card-limits-stale-new-turn",
            "limits may be stale - start new turn to refresh.",
        ),
        (
            "tui.status-card.limits-refresh-requested",
            "status-card-limits-refresh-requested",
            "refresh requested; run /status again shortly.",
        ),
        (
            "tui.status-card.limits-data-pending",
            "status-card-limits-data-pending",
            "data not available yet",
        ),
        (
            "tui.status-card.api-key-configured",
            "status-card-api-key-configured",
            "API key configured (run codex login to use ChatGPT)",
        ),
        (
            "tui.command-popup.no-matches",
            "command-popup-no-matches",
            "no matches",
        ),
        (
            "tui.approval.run-command-title",
            "approval-run-command-title",
            "Would you like to run the following command?",
        ),
        (
            "tui.approval.grant-permissions-title",
            "approval-grant-permissions-title",
            "Would you like to grant these permissions?",
        ),
        (
            "tui.approval.apply-patch-title",
            "approval-apply-patch-title",
            "Would you like to make the following edits?",
        ),
        (
            "tui.approval.yes-once",
            "approval-yes-once",
            "Yes, just this once",
        ),
        (
            "tui.approval.yes-proceed",
            "approval-yes-proceed",
            "Yes, proceed",
        ),
        (
            "tui.approval.allow-host-conversation",
            "approval-allow-host-conversation",
            "Yes, and allow this host for this conversation",
        ),
        (
            "tui.approval.allow-permissions-session",
            "approval-allow-permissions-session",
            "Yes, and allow these permissions for this session",
        ),
        (
            "tui.approval.allow-command-session",
            "approval-allow-command-session",
            "Yes, and don't ask again for this command in this session",
        ),
        (
            "tui.approval.allow-host-future",
            "approval-allow-host-future",
            "Yes, and allow this host in the future",
        ),
        (
            "tui.approval.block-host-future",
            "approval-block-host-future",
            "No, and block this host in the future",
        ),
        (
            "tui.approval.decline-command",
            "approval-decline-command",
            "No, continue without running it",
        ),
        (
            "tui.approval.tell-codex",
            "approval-tell-codex",
            "No, and tell Codex what to do differently",
        ),
        (
            "tui.approval.allow-files-session",
            "approval-allow-files-session",
            "Yes, and don't ask again for these files",
        ),
        (
            "tui.approval.grant-permissions-turn",
            "approval-grant-permissions-turn",
            "Yes, grant these permissions for this turn",
        ),
        (
            "tui.approval.grant-strict-review-turn",
            "approval-grant-strict-review-turn",
            "Yes, grant for this turn with strict auto review",
        ),
        (
            "tui.approval.grant-permissions-session",
            "approval-grant-permissions-session",
            "Yes, grant these permissions for this session",
        ),
        (
            "tui.approval.continue-without-permissions",
            "approval-continue-without-permissions",
            "No, continue without permissions",
        ),
        (
            "tui.approval.provide-requested-info",
            "approval-provide-requested-info",
            "Yes, provide the requested info",
        ),
        (
            "tui.approval.continue-without-info",
            "approval-continue-without-info",
            "No, but continue without it",
        ),
        (
            "tui.approval.cancel-request",
            "approval-cancel-request",
            "Cancel this request",
        ),
    ] {
        messages.insert(
            id.to_string(),
            Value::String(localizer.text(key, None, || english.to_string())),
        );
    }

    for (id, key, english) in [
        (
            "tui.session-card.model-label",
            "session-card-model-label",
            "model:",
        ),
        (
            "tui.session-card.directory-label",
            "session-card-directory-label",
            "directory:",
        ),
        (
            "tui.session-card.permissions-label",
            "session-card-permissions-label",
            "permissions:",
        ),
        (
            "tui.session-card.change-model-hint",
            "session-card-change-model-hint",
            "to change",
        ),
        (
            "tui.session-card.yolo-mode",
            "session-card-yolo-mode",
            "YOLO mode",
        ),
        ("tui.tooltip.label", "tooltip-label", "Tip:"),
        (
            "tui.tooltip.rename-threads",
            "tooltip-rename-threads",
            "Use /rename to rename your threads for easier thread resuming.",
        ),
        (
            "tui.composer.placeholder.explain-codebase",
            "composer-explain-codebase",
            "Explain this codebase",
        ),
        (
            "tui.composer.placeholder.summarize-commits",
            "composer-summarize-commits",
            "Summarize recent commits",
        ),
        (
            "tui.composer.placeholder.implement-feature",
            "composer-implement-feature",
            "Implement {feature}",
        ),
        (
            "tui.composer.placeholder.fix-file-bug",
            "composer-fix-file-bug",
            "Find and fix a bug in @filename",
        ),
        (
            "tui.composer.placeholder.write-file-tests",
            "composer-write-file-tests",
            "Write tests for @filename",
        ),
        (
            "tui.composer.placeholder.improve-file-docs",
            "composer-improve-file-docs",
            "Improve documentation in @filename",
        ),
        (
            "tui.composer.placeholder.review-current-changes",
            "composer-review-current-changes",
            "Run /review on my current changes",
        ),
        (
            "tui.composer.placeholder.list-skills",
            "composer-list-skills",
            "Use /skills to list available skills",
        ),
        (
            "tui.composer.placeholder.side-check-compatibility",
            "composer-side-check-compatibility",
            "Check recently modified functions for compatibility",
        ),
        (
            "tui.composer.placeholder.side-count-modified-files",
            "composer-side-count-modified-files",
            "How many files have been modified?",
        ),
        (
            "tui.composer.placeholder.side-check-scale",
            "composer-side-check-scale",
            "Will this algorithm scale well?",
        ),
    ] {
        messages.insert(
            id.to_string(),
            Value::String(localizer.text(key, None, || english.to_string())),
        );
    }

    for (id, key, arg_name, arg_value, english) in [
        (
            "tui.mcp.client-failed-to-start",
            "mcp-client-failed-to-start",
            "name",
            "openaiDeveloperDocs",
            "MCP client for `openaiDeveloperDocs` failed to start",
        ),
        (
            "tui.status-card.usage-note",
            "status-card-usage-note",
            "url",
            "https://chatgpt.com/codex/settings/usage",
            "Visit https://chatgpt.com/codex/settings/usage for up-to-date information on rate limits and credits",
        ),
        (
            "tui.status-line.context-remaining",
            "status-line-context-remaining",
            "percent",
            "42",
            "Context 42% left",
        ),
        (
            "tui.status-line.context-used",
            "status-line-context-used",
            "percent",
            "58",
            "Context 58% used",
        ),
        (
            "tui.status-line.tokens-used",
            "status-line-tokens-used",
            "tokens",
            "12.3K",
            "12.3K used",
        ),
        (
            "tui.status-line.quota-remaining",
            "status-line-quota-remaining",
            "percent",
            "82",
            "Quota 82%",
        ),
        (
            "tui.footer.context-remaining",
            "footer-context-remaining",
            "percent",
            "42",
            "42% context left",
        ),
        (
            "tui.footer.tokens-used",
            "footer-tokens-used",
            "tokens",
            "12.3K",
            "12.3K used",
        ),
        (
            "tui.slash-command.unrecognized",
            "slash-unrecognized-command",
            "name",
            "sdsd",
            "Unrecognized command '/sdsd'. Type \"/\" for a list of supported commands.",
        ),
    ] {
        messages.insert(
            id.to_string(),
            Value::String(
                localizer.text_with_string_arg(key, arg_name, arg_value, || english.to_string()),
            ),
        );
    }

    for command in SlashCommand::iter() {
        let (id, key) = command.description_metadata();
        messages.entry(id.to_string()).or_insert_with(|| {
            Value::String(localizer.text(key, None, || command.description().to_string()))
        });
    }

    messages.insert(
        "tui.history.worked-for".to_string(),
        Value::String(
            localizer.text("history-worked-for", Some(&duration_args), || {
                "Worked for 7m 57s".to_string()
            }),
        ),
    );
    messages.insert(
        "i18n.missing-key".to_string(),
        Value::String(localizer.text("i18n-missing-key", None, || "English fallback".to_string())),
    );

    json!({
        "schemaVersion": 1,
        "active": localizer.bundle.is_some(),
        "locale": localizer.locale.as_ref().map(ToString::to_string),
        "messages": messages,
    })
    .to_string()
}


/// Additional static Chinese UI labels bundled into the binary so they work even
/// when an older external language pack is installed or later re-synced.
static EXTRA_ZH_PAIRS: &[(&'static str, &'static str)] = &[
    ("Appearance", "外观"),
    ("Notifications", "通知"),
    ("Input", "输入"),
    ("Sessions", "会话"),
    ("Text selection", "文本选择"),
    ("Auto (default)", "自动（默认）"),
    ("Auto", "自动"),
    ("Concise", "简洁"),
    ("Detailed", "详细"),
    ("None", "无"),
    ("[x] On", "[x] 开"),
    ("[ ] Off", "[ ] 关"),
    ("On", "开"),
    ("Off", "关"),
    ("Send in 5s", "5 秒后发送"),
    ("Unavailable", "不可用"),
    ("Theme", "主题配色"),
    ("Choose a syntax color palette with a live preview", "选择带实时预览的语法高亮配色"),
    ("Effects", "特效"),
    ("Configure animations and composer effects", "配置动画与输入框特效"),
    ("Tips", "提示"),
    ("Show helpful shortcuts and suggestions", "显示实用快捷键与建议"),
    ("Status line colors", "状态栏颜色"),
    ("Use theme colors for the model, branch, and other status line details", "在模型、分支及其他状态栏信息中使用主题颜色"),
    ("Status line display", "状态栏显示"),
    ("Choose and reorder the information below the composer", "选择并调整输入框下方显示的信息及顺序"),
    ("Terminal title display", "终端标题显示"),
    ("Choose and reorder the information in your terminal tab or window title", "选择并调整终端标签页或窗口标题中的信息"),
    ("Let your terminal notify you when a turn finishes or approval is needed", "在一轮结束或需要审批时发送终端通知"),
    ("Notify when", "何时通知"),
    ("Notify only while you are away or while this terminal is focused too", "仅在终端未聚焦时通知，或终端聚焦时也通知"),
    ("Test notification", "测试通知"),
    ("Send in 5 seconds so you can switch apps before the notification appears", "5 秒后发送，方便你在通知出现前切换到其他应用"),
    ("Keyboard shortcuts", "键盘快捷键"),
    ("Browse actions and remap their keys", "浏览操作并重新绑定按键"),
    ("Start in Vim mode", "默认使用 Vim 模式"),
    ("Start new composers in Vim mode and use /vim for the current composer", "新输入框默认使用 Vim 模式，当前输入框可用 /vim 切换"),
    ("Paste detection", "粘贴检测"),
    ("Recognize pasted-text bursts and keep multiline input together", "识别连续粘贴文本并保持多行输入完整"),
    ("Mouse scroll speed", "鼠标滚动速度"),
    ("Adjust how far the fullscreen transcript scrolls with the mouse wheel", "调整全屏记录中鼠标滚轮的滚动幅度"),
    ("Automatic recaps", "自动回顾摘要"),
    ("Prepare recaps while the terminal is unfocused", "在终端未聚焦时预先准备会话回顾"),
    ("Session picker layout", "会话选择器布局"),
    ("Choose tighter rows or a roomier list when resuming and forking conversations", "恢复或派生会话时选择紧凑行距或宽松列表"),
    ("Resume directory", "恢复会话目录"),
    ("Choose which working directory to use when the current directory and saved session differ", "当当前目录与已保存会话目录不同时，选择使用哪个工作目录"),
    ("Model providers", "模型提供方"),
    ("Choose the default provider for new chats on the connected server", "选择当前服务器上新会话的默认模型提供方"),
    ("Reasoning summary", "推理摘要"),
    ("Choose the reasoning summary style for new chats", "选择新会话的推理摘要样式"),
    ("Choose the reasoning summary style for new chats on the connected server", "选择当前服务器上新会话的推理摘要样式"),
    ("Copy on select", "选中即复制"),
    ("Copy transcript, footer, and composer selections on release; Auto follows terminal defaults", "松开鼠标即复制记录、页脚和输入框中的选区；自动模式跟随终端默认行为"),
    ("Deselect after copy", "复制后取消选中"),
    ("Remove read-only transcript and footer highlights after automatic copy succeeds", "自动复制成功后移除只读记录与页脚的高亮"),
    ("Right-click paste", "右键粘贴"),
    ("Collapse turn details", "折叠回合详情"),
    ("Summarize tool calls in the conversation", "在对话中折叠汇总工具调用详情"),
    ("Auto-close Command Center", "自动关闭命令中心"),
    ("Close the sidebar after you switch chats in /agents", "在 /agents 中切换会话后自动关闭侧边栏"),
    ("Paste when nothing is selected, with Auto following platform defaults and On also enabling macOS", "无选中内容时粘贴：自动模式跟随平台默认，开启模式同时启用 macOS 支持"),
    ("Choose visual effects", "选择视觉特效"),
    ("Configure visual effects", "配置视觉特效"),
    ("Choose a mouse-wheel speed for the fullscreen transcript", "选择全屏对话记录的鼠标滚轮速度"),
    ("Choose the working directory when resuming, with --cd taking precedence for this session", "选择恢复会话时使用的工作目录（本会话中 --cd 参数优先）"),
    ("Always", "总是"),
    ("Unfocused", "仅未聚焦时"),
    ("Dense", "紧凑"),
    ("Comfortable", "宽松"),
    ("Current directory", "当前目录"),
    ("Session directory", "会话目录"),
    ("Ask", "询问"),
    ("Edited", "已编辑"),
    ("Edited files", "已编辑多个文件"),
    ("Failed to apply patch", "应用补丁失败"),
    ("✘ Failed to apply patch", "✘ 应用补丁失败"),
    ("(error details unavailable)", "（无错误详情）"),
    ("Error: ", "错误："),
    ("Failed: ", "失败："),
    ("Animations", "动画效果"),
    ("Composer stars", "输入框星光特效"),
    ("Starfield", "星空背景"),
    ("Shimmer", "微光效果"),
    ("1× (default)", "1×（默认）"),
    (" to interrupt)", " 中断)"),
    ("to interrupt", "中断"),
    ("First item", "第一项"),
    ("Last item", "最后一项"),
    (" to stop & leave", " 停止并退出"),
    (" scope · ", " 作用域 · "),
    ("enable persistent mode", "启用持久模式"),
    ("Cancel", "取消"),
    ("Close", "关闭"),
    ("Retry", "重试"),
    ("Try again", "再试一次"),
    ("Continue", "继续"),
    ("Yes", "是"),
    ("No", "否"),
    ("Back", "返回"),
    ("Quit", "退出"),
    ("Back to plugins", "返回插件列表"),
    ("Return to the current session", "返回当前会话"),
    ("Return to the plugin list", "返回插件列表"),
    ("Keep waiting", "继续等待"),
    ("Dismiss and keep waiting", "忽略并继续等待"),
    ("Stop and retry", "停止并重试"),
    ("Retry with a faster model", "换用更快的模型重试"),
    ("Yes, continue anyway", "是，仍然继续"),
    ("Loading models…", "正在加载模型…"),
    ("Loading apps...", "正在加载应用…"),
    ("Loading installed and available apps...", "正在加载已安装和可用的应用…"),
    ("Failed to load apps.", "加载应用失败。"),
    ("App directory unavailable", "应用目录不可用"),
    ("Loading permission profiles…", "正在加载权限配置…"),
    ("Loading plugins...", "正在加载插件…"),
    ("Loading plugin details...", "正在加载插件详情…"),
    ("Failed to load plugins.", "加载插件失败。"),
    ("Plugin marketplace unavailable", "插件市场不可用"),
    ("Marketplace add failed", "添加插件市场失败"),
    ("Marketplace removal failed", "移除插件市场失败"),
    ("Plugin detail unavailable", "插件详情不可用"),
    ("Failed to load plugin details.", "加载插件详情失败。"),
    ("Install plugin", "安装插件"),
    ("Uninstall plugin", "卸载插件"),
    ("Install this plugin now", "立即安装此插件"),
    ("Remove this plugin now", "立即移除此插件"),
    ("Plugins", "插件"),
    ("Apps", "应用"),
    ("Skills", "技能"),
    ("Enable/Disable Skills", "启用/禁用技能"),
    ("Experimental features", "实验性功能"),
    ("Saving… Closing this popup will not cancel the write.", "正在保存… 关闭此弹窗不会取消写入。"),
    ("Selections retained. Save to retry, or cancel to close.", "已保留所选内容。请保存以重试，或取消关闭。"),
    ("Use memories", "使用记忆"),
    ("Generate memories", "生成记忆"),
    ("Reset all memories", "重置所有记忆"),
    ("Memories", "记忆"),
    ("Reset all memories?", "确定重置所有记忆？"),
    ("How was this?", "这次体验如何？"),
    ("Include logs and session history?", "是否包含日志和会话记录？"),
    ("Copy to clipboard", "复制到剪贴板"),
    ("Review against a base branch", "针对基准分支进行 Review"),
    ("Review uncommitted changes", "Review 未提交的更改"),
    ("Review a commit", "Review 某个提交"),
    ("Custom review instructions", "自定义 Review 指令"),
    ("Select a review preset", "选择 Review 预设"),
    ("Select a commit to review", "选择要 Review 的提交"),
    ("Update Model Permissions", "更新模型权限"),
    ("Auto-review Denials", "自动审核拒绝记录"),
    ("Usage limit resets", "用量额度重置"),
    ("Checking your available resets...", "正在检查可用重置次数…"),
    ("Loading...", "正在加载…"),
    ("Keep using the current working directory", "继续使用当前工作目录"),
    ("Continue current conversation", "继续当前对话"),
    ("Loading worktrees…", "正在加载工作树…"),
    ("Managed worktrees", "管理工作树"),
    ("Delete worktree", "删除工作树"),
    ("Copy working directory", "复制工作目录"),
    ("(output unavailable)", "（无输出内容）"),
    ("■ Conversation interrupted - use /feedback if something went wrong", "■ 对话已中断 - 如有问题请使用 /feedback"),
    ("IDE context is off.", "IDE 上下文已关闭。"),
    ("IDE context", "IDE 上下文"),
    ("Apps unavailable", "应用不可用"),
    ("Pets unavailable", "宠物功能不可用"),
    ("Review findings", "查看检查结果"),
    ("Acknowledge findings and continue", "知悉检查结果并继续"),
    ("Chat paused as a precaution", "对话已出于安全考虑暂停"),
    ("Ran", "已执行"),
    ("Running", "正在执行"),
    ("You ran", "你执行了"),
    ("tool calls", "次工具调用"),
    ("Explored files", "查看了文件"),
    ("ran", "执行了"),
    ("command", "条命令"),
    ("commands", "条命令"),
    ("Tip", "提示"),
];

pub(crate) fn tr_static(text: &'static str) -> &'static str {
    if active_locale().starts_with("zh") {
        for pair in EXTRA_ZH_PAIRS.iter() {
            if pair.0 == text {
                return pair.1;
            }
        }
        if let Some(zh) = lookup_ui_exact(text) {
            return zh;
        }
    }
    text
}

/// Whether built-in Chinese display translation is active. Runtime locale is fixed at startup.
pub(crate) fn is_zh_ui() -> bool {
    static ZH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ZH.get_or_init(|| active_locale().starts_with("zh"))
}

lazy_static::lazy_static! {
    static ref UI_ZH_MAP: std::collections::HashMap<&'static str, &'static str> =
        ui_tables::UI_ZH_PAIRS.iter().map(|(k, v)| (*k, *v)).collect();
}

fn lookup_ui_exact(text: &str) -> Option<&'static str> {
    UI_ZH_MAP.get(text).copied()
}

fn ui_numeric_like(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == ',')
}

fn template_used_mask(zht: &str) -> u64 {
    let bytes = zht.as_bytes();
    let mut mask = 0u64;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let mut j = i + 1;
            let mut num: u64 = 0;
            let mut digits = 0usize;
            while j < bytes.len() && bytes[j].is_ascii_digit() && digits <= 2 {
                num = num * 10 + (bytes[j] - b'0') as u64;
                j += 1;
                digits += 1;
            }
            if digits > 0 && j < bytes.len() && bytes[j] == b'}' && num < 64 {
                mask |= 1u64 << num;
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    mask
}

lazy_static::lazy_static! {
    static ref UI_TEMPLATES_MASKED: Vec<(&'static [&'static str], &'static str, bool, u64)> =
        ui_tables::UI_TEMPLATES
            .iter()
            .map(|(p, z, ng)| (*p, *z, *ng, template_used_mask(z)))
            .collect();
}

fn is_sentence_starter_word(head: &str) -> bool {
    const STARTERS: &[&str] = &[
        "this", "the", "no", "a", "an", "your", "you", "selected", "waiting", "starting",
        "failed", "cannot", "could", "for", "with", "and", "to", "each", "any", "my", "our",
    ];
    STARTERS.iter().any(|s| head.eq_ignore_ascii_case(s))
}

fn match_ui_template(
    parts: &[&str],
    zht: &str,
    used_mask: u64,
    text: &str,
    numeric_guard: bool,
) -> Option<String> {
    if parts.len() < 2 || parts.len() > 33 {
        return None;
    }
    let n = parts.len() - 1;
    if !text.starts_with(parts[0]) {
        return None;
    }
    let mut cursor = parts[0].len();
    let mut args: Vec<&str> = Vec::with_capacity(n);
    for lit in &parts[1..n] {
        if lit.is_empty() {
            return None;
        }
        let rel = text.get(cursor..)?.find(*lit)?;
        let pos = cursor + rel;
        args.push(text.get(cursor..pos)?);
        cursor = pos + lit.len();
    }
    let last = parts[n];
    if !last.is_empty() {
        let rest = text.get(cursor..)?;
        if !rest.ends_with(last) {
            return None;
        }
        let end = text.len().checked_sub(last.len())?;
        if end < cursor {
            return None;
        }
        args.push(text.get(cursor..end)?);
    } else {
        args.push(text.get(cursor..)?);
    }
    if numeric_guard && (args.is_empty() || !ui_numeric_like(args[0])) {
        return None;
    }
    // Rule A: never silently drop non-trivial captured text (only plural suffixes/whitespace/duplicates).
    for (i, arg) in args.iter().enumerate() {
        if used_mask & (1u64 << i) == 0 {
            let is_trivial = arg.is_empty() || *arg == "s" || arg.trim().is_empty();
            let is_dup = args
                .iter()
                .enumerate()
                .any(|(j, other)| j != i && (used_mask & (1u64 << j)) != 0 && other == arg);
            if !is_trivial && !is_dup {
                return None;
            }
        }
    }
    // Rule B: unanchored start must not swallow English sentence starters or multi-word English prefixes.
    if parts[0].is_empty() && !numeric_guard && !args.is_empty() {
        let head = args[0].trim();
        if is_sentence_starter_word(head) {
            return None;
        }
        let words = head.split_whitespace().count();
        if words >= 2
            && head
                .split_whitespace()
                .any(|w| w.chars().filter(|c| c.is_ascii_alphabetic()).count() >= 3)
        {
            return None;
        }
    }
    // Rule C: unanchored start + (unanchored end OR slot0 dropped) requires long inner literal.
    if parts[0].is_empty() && !numeric_guard {
        let longest = parts.iter().map(|p| p.chars().count()).max().unwrap_or(0);
        let slot0_used = (used_mask & 1) != 0;
        if (parts[n].is_empty() || !slot0_used) && longest < 14 {
            return None;
        }
    }
    // Rule D1: prefix-style templates only allow indent/marker in slot0.
    if parts[0].is_empty() && !numeric_guard && !args.is_empty() {
        let p1_alnum = parts[1].chars().next().is_some_and(|c| c.is_ascii_alphanumeric());
        if p1_alnum && args[0].chars().any(|c| c.is_ascii_alphabetic()) {
            return None;
        }
    }
    // Rules D2 & D3: reject untranslated English prose embedded into Chinese templates.
    if !numeric_guard && !args.is_empty() {
        let a0 = args[0].trim();
        let has_alpha = a0.chars().any(|c| c.is_ascii_alphabetic());
        let looks_id = a0
            .chars()
            .any(|c| matches!(c, '/' | '\\' | '.' | '`' | '\'' | '"' | ':' | '_' | '-' | '{' | '%'));
        let has_digit = a0.chars().any(|c| c.is_ascii_digit());
        if has_alpha {
            if n == 1 && parts[1].is_empty() && !parts[0].is_empty() {
                let p0 = parts[0];
                let label_sep = p0.ends_with(':')
                    || p0.ends_with('：')
                    || p0.ends_with('·')
                    || p0.ends_with('—')
                    || p0.ends_with('=')
                    || p0.ends_with('(')
                    || p0.ends_with('/')
                    || p0.ends_with('#')
                    || p0.ends_with(" - ")
                    || p0.ends_with("...")
                    || p0.ends_with('…')
                    || p0.ends_with('›')
                    || p0.ends_with(']');
                if !label_sep && !looks_id && !has_digit {
                    let w: Vec<&str> = a0.split_whitespace().collect();
                    let low_pure = w
                        .iter()
                        .filter(|x| {
                            x.chars().count() >= 3
                                && x.chars().all(|c| c.is_ascii_lowercase())
                        })
                        .count();
                    if w.len() >= 3 || (w.len() >= 2 && low_pure > 0) {
                        return None;
                    }
                }
            }
            if parts[0].is_empty() {
                let z_cjk = zht
                    .chars()
                    .next()
                    .is_some_and(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
                if z_cjk && !looks_id && !has_digit {
                    return None;
                }
            }
        }
        // Rule D3: open-tail trailing slot is an untranslated multi-word English sentence.
        if parts[n].is_empty() {
            let last_slot = n - 1;
            if last_slot < args.len() {
                let la = args[last_slot].trim();
                if !la.is_empty()
                    && !la.starts_with('`')
                    && !la.starts_with('\'')
                    && !la.starts_with('"')
                    && !la.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
                {
                    let lw: Vec<&str> = la.split_whitespace().collect();
                    let pure_low = lw
                        .iter()
                        .filter(|x| {
                            x.chars().count() >= 4
                                && x.chars().all(|c| c.is_ascii_lowercase())
                        })
                        .count();
                    if lw.len() >= 3 && pure_low >= 2 {
                        return None;
                    }
                }
            }
        }
    }

    // Captured args are inserted verbatim (no recursive translation of paths, keys, model names).
    let mut out = zht.to_string();
    for (i, arg) in args.iter().enumerate().rev() {
        if used_mask & (1u64 << i) != 0 {
            out = out.replace(&format!("{{{i}}}"), arg);
        }
    }
    Some(out)
}

fn tr_ui_rec(text: &str, depth: u8) -> String {
    if text.is_empty() {
        return String::new();
    }
    if let Some(zh) = lookup_ui_exact(text) {
        return zh.to_string();
    }
    if depth < 2 {
        let trimmed = text.trim_matches('\n');
        if trimmed.len() != text.len() {
            if let Some(zh) = lookup_ui_exact(trimmed) {
                let lead = text.chars().take_while(|&c| c == '\n').count();
                let trail = text.chars().rev().take_while(|&c| c == '\n').count();
                let mut out = String::new();
                for _ in 0..lead {
                    out.push('\n');
                }
                out.push_str(zh);
                for _ in 0..trail {
                    out.push('\n');
                }
                return out;
            }
        }
    }
    for (parts, zht, numeric_guard, mask) in UI_TEMPLATES_MASKED.iter() {
        if let Some(out) = match_ui_template(parts, zht, *mask, text, *numeric_guard) {
            return out;
        }
    }
    text.to_string()
}

/// Display-only Chinese UI string translation. Never mutates internal state, commands, or model text.
pub(crate) fn tr_ui(text: &str) -> String {
    if !is_zh_ui() {
        return text.to_string();
    }
    tr_ui_rec(text, 0)
}

fn is_global_safe_exact(key: &str) -> bool {
    if matches!(key, "True" | "False" | "None" | "true" | "false" | "null") {
        return false;
    }
    if matches!(
        key,
        "Subagents" | "Files" | "Cancel" | "Retry" | "Close" | "Dismiss" | "Retrying…" | "Opening…"
    ) {
        return true;
    }
    let trimmed = key.trim();
    if trimmed.chars().count() < 6 || !key.contains(' ') {
        return false;
    }
    if trimmed.starts_with(|c: char| c.is_ascii_lowercase())
        && !(trimmed.contains(':')
            || trimmed.contains('·')
            || trimmed.contains('—')
            || trimmed.contains('…')
            || trimmed.contains('`'))
    {
        return false;
    }
    if matches!(trimmed, "Permission denied" | "Access is denied." | "Operation not permitted") {
        return false;
    }
    true
}

fn is_global_safe_template(parts: &[&str]) -> bool {
    if parts.len() < 2 {
        return false;
    }
    let longest = parts.iter().map(|p| p.chars().count()).max().unwrap_or(0);
    if longest >= 20 {
        return true;
    }
    let p0 = parts[0];
    if !p0.is_empty()
        && p0.chars().count() >= 6
        && (p0.contains(' ') || p0.contains("..."))
        && (p0.ends_with(":")
            || p0.ends_with(": ")
            || p0.ends_with("·")
            || p0.ends_with("· ")
            || p0.ends_with("—")
            || p0.ends_with("=")
            || p0.ends_with("(")
            || p0.ends_with("/")
            || p0.contains("..."))
    {
        return true;
    }
    false
}

lazy_static::lazy_static! {
    static ref GLOBAL_UI_TEMPLATES: Vec<(&'static [&'static str], &'static str, bool, u64)> =
        UI_TEMPLATES_MASKED
            .iter()
            .filter(|(p, _, _, _)| is_global_safe_template(p))
            .copied()
            .collect();
}

/// Stricter UI-only translation for global render boundary hooks. Combined with
/// transcript/input guards in TUI render sites, model/tool/prompt text is untouched.
fn tr_ui_global_rec(text: &str, depth: u8) -> String {
    if text.is_empty() {
        return String::new();
    }
    if is_global_safe_exact(text) {
        if let Some(zh) = lookup_ui_exact(text) {
            return zh.to_string();
        }
    }
    if depth < 2 {
        let is_ws = |c: char| c == ' ' || c == '\t' || c == '\r' || c == '\n';
        let trimmed = text.trim_matches(is_ws);
        if trimmed.len() != text.len() && is_global_safe_exact(trimmed) {
            if let Some(zh) = lookup_ui_exact(trimmed) {
                let lead_bytes = text.len() - text.trim_start_matches(is_ws).len();
                let trail_bytes = text.len() - text.trim_end_matches(is_ws).len();
                let mut out = String::new();
                out.push_str(&text[..lead_bytes]);
                out.push_str(zh);
                if trail_bytes > 0 {
                    out.push_str(&text[text.len() - trail_bytes..]);
                }
                return out;
            }
        }
    }
    for (parts, zht, numeric_guard, mask) in GLOBAL_UI_TEMPLATES.iter() {
        if let Some(out) = match_ui_template(parts, zht, *mask, text, *numeric_guard) {
            return out;
        }
    }
    text.to_string()
}

pub(crate) fn ratatui_ui_text_hook(text: &str) -> String {
    if !is_zh_ui() {
        return text.to_string();
    }
    tr_ui_global_rec(text, 0)
}

/// Guard for TUI call sites to suppress ratatui-level global translation in a scope.
pub(crate) fn suppress_global_hook() -> ratatui_core::ui_hook::UiTextHookSuppressGuard {
    ratatui_core::ui_hook::suppress_ui_text_hook()
}

/// Display-only translation of plain UI line spans (e.g. section headers).
pub(crate) fn tr_line(line: Line<'static>) -> Line<'static> {
    if !is_zh_ui() {
        return line;
    }
    if !line.spans.is_empty() {
        let mut full = String::new();
        for sp in &line.spans {
            full.push_str(sp.content.as_ref());
        }
        let whole = tr_ui(&full);
        if whole != full {
            let base_style = line
                .spans
                .iter()
                .find(|s| !s.content.trim().is_empty())
                .map(|s| s.style)
                .unwrap_or(line.spans[0].style);
            let mut out = Line::from(Span::styled(whole, base_style));
            out.style = line.style;
            out.alignment = line.alignment;
            return out;
        }
    }
    let spans: Vec<Span<'static>> = line
        .spans
        .into_iter()
        .map(|span| Span::styled(tr_ui(span.content.as_ref()), span.style))
        .collect();
    let mut out = Line::from(spans);
    out.style = line.style;
    out.alignment = line.alignment;
    out
}

/// Display-only translation for the status indicator header text. Internal status
/// header values are never mutated, so reasoning/approval comparisons stay intact.
pub(crate) fn tr_status_header(text: &str) -> String {
    if !active_locale().starts_with("zh") {
        return text.to_string();
    }
    match text {
        "Thinking" => return "思考中".to_string(),
        "Thinking…" | "Thinking..." => return "思考中…".to_string(),
        "Working" => return "处理中".to_string(),
        "Reviewing approval request" => return "正在处理权限请求".to_string(),
        "Compacting context" => return "正在压缩上下文".to_string(),
        _ => {}
    }
    if let Some(rest) = text.strip_prefix("Checking ") {
        if let Some(skill) = rest.strip_suffix(" skill") {
            return format!("正在检查 {skill} 技能");
        }
        if let Some(skills) = rest.strip_suffix(" skills") {
            return format!("正在检查 {skills} 项技能");
        }
        return format!("正在检查 {rest}");
    }
    tr_ui(text)
}
