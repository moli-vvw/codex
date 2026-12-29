//! Display-only runtime UI text localization hook (fork patch for Codex i18n).
//! Calls a registered UI allowlist callback. Never mutates non-UI strings.

extern crate alloc;

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use crate::text::{Line, Span};

#[cfg(feature = "std")]
type HookFn = fn(&str) -> String;

#[cfg(feature = "std")]
static HOOK: std::sync::OnceLock<HookFn> = std::sync::OnceLock::new();

/// Register the global UI text translation callback once at startup.
#[cfg(feature = "std")]
pub fn set_ui_text_hook(hook: HookFn) {
    let _ = HOOK.set(hook);
}

/// Translate a full string via the registered hook; returns None when unavailable.
pub fn translate_str(text: &str) -> Option<String> {
    #[cfg(feature = "std")]
    {
        if text.is_empty() {
            return None;
        }
        let hook = HOOK.get().copied()?;
        Some(hook(text))
    }
    #[cfg(not(feature = "std"))]
    {
        let _ = text;
        None
    }
}

/// Localize a Line before truncation/drawing: whole-line match first, then per-span.
pub fn localize_line<'a>(line: &Line<'a>) -> Line<'a> {
    if line.spans.is_empty() {
        return line.clone();
    }
    let full: Cow<'_, str> = if line.spans.len() == 1 {
        Cow::Borrowed(line.spans[0].content.as_ref())
    } else {
        let mut s = String::new();
        for sp in &line.spans {
            s.push_str(sp.content.as_ref());
        }
        Cow::Owned(s)
    };
    if let Some(t) = translate_str(full.as_ref()) {
        if t != full.as_ref() {
            let base_style = line
                .spans
                .iter()
                .find(|sp| !sp.content.trim().is_empty())
                .map(|sp| sp.style)
                .unwrap_or(line.spans[0].style);
            let mut out = Line {
                style: line.style,
                alignment: line.alignment,
                spans: Vec::new(),
            };
            out.spans.push(Span {
                style: base_style,
                content: Cow::Owned(t),
            });
            return out;
        }
    }
    let mut changed = false;
    let mut spans = Vec::with_capacity(line.spans.len());
    for sp in &line.spans {
        if let Some(t) = translate_str(sp.content.as_ref()) {
            if t != sp.content.as_ref() {
                changed = true;
                spans.push(Span {
                    style: sp.style,
                    content: Cow::Owned(t),
                });
                continue;
            }
        }
        spans.push(sp.clone());
    }
    if changed {
        Line {
            style: line.style,
            alignment: line.alignment,
            spans,
        }
    } else {
        line.clone()
    }
}

/// Localize a single Span before truncation/drawing.
pub fn localize_span<'a>(span: &Span<'a>) -> Span<'a> {
    if let Some(t) = translate_str(span.content.as_ref()) {
        if t != span.content.as_ref() {
            return Span {
                style: span.style,
                content: Cow::Owned(t),
            };
        }
    }
    span.clone()
}

/// Localize a vector of Lines before Paragraph wrapping/layout.
pub fn localize_lines<'a>(lines: Vec<Line<'a>>) -> Vec<Line<'a>> {
    lines.into_iter().map(|l| localize_line(&l)).collect()
}
