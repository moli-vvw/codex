//! Approval, denial, and review-status transcript cells.

use super::*;
use crate::style::accent_color;

fn truncate_exec_snippet(full_cmd: &str) -> String {
    let mut snippet = match full_cmd.split_once('\n') {
        Some((first, _)) => format!("{first} ..."),
        None => full_cmd.to_string(),
    };
    snippet = truncate_text(&snippet, /*max_graphemes*/ 80);
    snippet
}

fn exec_snippet(command: &[String]) -> String {
    let full_cmd = strip_bash_lc_and_escape(command);
    truncate_exec_snippet(&full_cmd)
}

fn non_empty_exec_snippet(command: &[String]) -> Option<String> {
    let snippet = exec_snippet(command);
    (!snippet.is_empty()).then_some(snippet)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReviewDecision {
    Approved,
    ApprovedExecpolicyAmendment {
        proposed_execpolicy_amendment: ExecPolicyAmendment,
    },
    ApprovedForSession,
    NetworkPolicyAmendment {
        network_policy_amendment: NetworkPolicyAmendment,
    },
    Denied,
    TimedOut,
    Abort,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ApprovalDecisionSubject {
    Command(Vec<String>),
    NetworkAccess { target: String },
}

fn ui_span(s: &str) -> Span<'static> {
    let zh = match s {
        " for codex to apply " => " Codex ".to_string(),
        " the request to run " => "运行请求：".to_string(),
        " for " => "：".to_string(),
        _ => crate::i18n::tr_ui(s),
    };
    Span::from(zh)
}

fn ui_bold(s: &str) -> Span<'static> {
    crate::i18n::tr_ui(s).bold()
}

pub fn new_approval_decision_cell(
    subject: ApprovalDecisionSubject,
    decision: ReviewDecision,
    actor: ApprovalDecisionActor,
) -> Box<dyn HistoryCell> {
    use ReviewDecision::*;
    use codex_protocol::approvals::NetworkPolicyRuleAction;

    let (symbol, summary): (Span<'static>, Vec<Span<'static>>) = match decision {
        Approved => match subject {
            ApprovalDecisionSubject::Command(command) => {
                let summary = if let Some(snippet) = non_empty_exec_snippet(&command) {
                    vec![
                        ui_span(actor.subject()),
                        ui_bold("approved"),
                        ui_span(" codex to run "),
                        Span::from(snippet).dim(),
                        ui_bold(" this time"),
                    ]
                } else {
                    vec![
                        ui_span(actor.subject()),
                        ui_bold("approved"),
                        ui_span(" this request"),
                        ui_bold(" this time"),
                    ]
                };
                ("✔ ".green(), summary)
            }
            ApprovalDecisionSubject::NetworkAccess { target } => (
                "✔ ".green(),
                vec![
                    ui_span(actor.subject()),
                    ui_bold("approved"),
                    ui_span(" codex network access to "),
                    Span::from(target).dim(),
                    ui_bold(" this time"),
                ],
            ),
        },
        ApprovedExecpolicyAmendment {
            proposed_execpolicy_amendment,
        } => {
            let snippet = Span::from(exec_snippet(&proposed_execpolicy_amendment.command)).dim();
            (
                "✔ ".green(),
                vec![
                    ui_span(actor.subject()),
                    ui_bold("approved"),
                    ui_span(" codex to always run commands that start with "),
                    snippet,
                ],
            )
        }
        ApprovedForSession => match subject {
            ApprovalDecisionSubject::Command(command) => {
                let summary = if let Some(snippet) = non_empty_exec_snippet(&command) {
                    vec![
                        ui_span(actor.subject()),
                        ui_bold("approved"),
                        ui_span(" codex to run "),
                        Span::from(snippet).dim(),
                        ui_bold(" every time this session"),
                    ]
                } else {
                    vec![
                        ui_span(actor.subject()),
                        ui_bold("approved"),
                        ui_span(" this request"),
                        ui_bold(" every time this session"),
                    ]
                };
                ("✔ ".green(), summary)
            }
            ApprovalDecisionSubject::NetworkAccess { target } => (
                "✔ ".green(),
                vec![
                    ui_span(actor.subject()),
                    ui_bold("approved"),
                    ui_span(" codex network access to "),
                    Span::from(target).dim(),
                    ui_bold(" every time this session"),
                ],
            ),
        },
        NetworkPolicyAmendment {
            network_policy_amendment,
        } => {
            let target = match subject {
                ApprovalDecisionSubject::NetworkAccess { target } => target,
                ApprovalDecisionSubject::Command(_) => network_policy_amendment.host,
            };
            match network_policy_amendment.action {
                NetworkPolicyRuleAction::Allow => (
                    "✔ ".green(),
                    vec![
                        ui_span(actor.subject()),
                        ui_bold("persisted"),
                        ui_span(" Codex network access to "),
                        Span::from(target).dim(),
                    ],
                ),
                NetworkPolicyRuleAction::Deny => (
                    "✗ ".red(),
                    vec![
                        ui_span(actor.subject()),
                        ui_bold("denied"),
                        ui_span(" codex network access to "),
                        Span::from(target).dim(),
                        ui_span(" and saved that rule"),
                    ],
                ),
            }
        }
        Denied => match subject {
            ApprovalDecisionSubject::Command(command) => {
                let summary = if let Some(snippet) = non_empty_exec_snippet(&command) {
                    let snippet = Span::from(snippet).dim();
                    match actor {
                        ApprovalDecisionActor::User => vec![
                            ui_span(actor.subject()),
                            ui_bold("did not approve"),
                            ui_span(" codex to run "),
                            snippet,
                        ],
                        ApprovalDecisionActor::Guardian => vec![
                            ui_span("Request "),
                            ui_bold("denied"),
                            ui_span(" for codex to run "),
                            snippet,
                        ],
                    }
                } else {
                    match actor {
                        ApprovalDecisionActor::User => vec![
                            ui_span(actor.subject()),
                            ui_bold("did not approve"),
                            ui_span(" this request"),
                        ],
                        ApprovalDecisionActor::Guardian => {
                            vec![ui_span("Request "), ui_bold("denied")]
                        }
                    }
                };
                ("✗ ".red(), summary)
            }
            ApprovalDecisionSubject::NetworkAccess { target } => (
                "✗ ".red(),
                vec![
                    ui_span(actor.subject()),
                    ui_bold("did not approve"),
                    ui_span(" codex network access to "),
                    Span::from(target).dim(),
                ],
            ),
        },
        TimedOut => match subject {
            ApprovalDecisionSubject::Command(command) => {
                let summary = if let Some(snippet) = non_empty_exec_snippet(&command) {
                    vec![
                        ui_span("Review "),
                        ui_bold("timed out"),
                        ui_span(" before codex could run "),
                        Span::from(snippet).dim(),
                    ]
                } else {
                    vec![
                        ui_span("Review "),
                        ui_bold("timed out"),
                        ui_span(" before this request could be approved"),
                    ]
                };
                ("✗ ".red(), summary)
            }
            ApprovalDecisionSubject::NetworkAccess { target } => (
                "✗ ".red(),
                vec![
                    ui_span("Review "),
                    ui_bold("timed out"),
                    ui_span(" before codex could access "),
                    Span::from(target).dim(),
                ],
            ),
        },
        Abort => match subject {
            ApprovalDecisionSubject::Command(command) => {
                let summary = if let Some(snippet) = non_empty_exec_snippet(&command) {
                    vec![
                        ui_span(actor.subject()),
                        ui_bold("canceled"),
                        ui_span(" the request to run "),
                        Span::from(snippet).dim(),
                    ]
                } else {
                    vec![
                        ui_span(actor.subject()),
                        ui_bold("canceled"),
                        ui_span(" this request"),
                    ]
                };
                ("✗ ".red(), summary)
            }
            ApprovalDecisionSubject::NetworkAccess { target } => (
                "✗ ".red(),
                vec![
                    ui_span(actor.subject()),
                    ui_bold("canceled"),
                    ui_span(" the request for codex network access to "),
                    Span::from(target).dim(),
                ],
            ),
        },
    };

    Box::new(PrefixedWrappedHistoryCell::new(
        Line::from(summary),
        symbol,
        "  ",
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalDecisionActor {
    User,
    Guardian,
}

impl ApprovalDecisionActor {
    fn subject(self) -> &'static str {
        match self {
            Self::User => "You ",
            Self::Guardian => "Auto-reviewer ",
        }
    }
}

pub fn new_guardian_denied_patch_request(files: Vec<String>) -> Box<dyn HistoryCell> {
    let mut summary = vec![
        ui_span("Request "),
        ui_bold("denied"),
        ui_span(" for codex to apply "),
    ];
    if files.len() == 1 {
        summary.push(ui_span("a patch touching "));
        summary.push(Span::from(files[0].clone()).dim());
    } else {
        summary.push(ui_span("a patch touching "));
        summary.push(Span::from(files.len().to_string()).dim());
        summary.push(ui_span(" files"));
    }

    Box::new(PrefixedWrappedHistoryCell::new(
        Line::from(summary),
        "✗ ".red(),
        "  ",
    ))
}

pub fn new_guardian_denied_action_request(summary: String) -> Box<dyn HistoryCell> {
    let line = Line::from(vec![
        ui_span("Request "),
        ui_bold("denied"),
        ui_span(" for "),
        Span::from(summary).dim(),
    ]);
    Box::new(PrefixedWrappedHistoryCell::new(line, "✗ ".red(), "  "))
}

pub fn new_guardian_timed_out_patch_request(files: Vec<String>) -> Box<dyn HistoryCell> {
    let mut summary = vec![
        ui_span("Review "),
        ui_bold("timed out"),
        ui_span(" before codex could apply "),
    ];
    if files.len() == 1 {
        summary.push(ui_span("a patch touching "));
        summary.push(Span::from(files[0].clone()).dim());
    } else {
        summary.push(ui_span("a patch touching "));
        summary.push(Span::from(files.len().to_string()).dim());
        summary.push(ui_span(" files"));
    }

    Box::new(PrefixedWrappedHistoryCell::new(
        Line::from(summary),
        "✗ ".red(),
        "  ",
    ))
}

pub fn new_guardian_timed_out_action_request(summary: String) -> Box<dyn HistoryCell> {
    let line = Line::from(vec![
        ui_span("Review "),
        ui_bold("timed out"),
        ui_span(" before "),
        Span::from(summary).dim(),
    ]);
    Box::new(PrefixedWrappedHistoryCell::new(line, "✗ ".red(), "  "))
}

/// Accented history cell line showing the current review status.
pub(crate) fn new_review_status_line(message: String) -> PlainHistoryCell {
    PlainHistoryCell {
        lines: vec![Line::from(message.fg(accent_color()))],
    }
}
