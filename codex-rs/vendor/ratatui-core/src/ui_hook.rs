//! Display-only runtime UI text localization hook (fork patch for Codex i18n).
//! Runs only through a registered allowlist callback. Never called for strings
//! while `with_ui_text_hook_suppressed` is active.

extern crate alloc;

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use crate::text::{Line, Span};

#[cfg(feature = "std")]
mod imp {
    use super::HookFn;
    use core::cell::Cell;
    use std::sync::OnceLock;

    pub(super) static HOOK: OnceLock<HookFn> = OnceLock::new();

    thread_local! {
        static SUPPRESS_DEPTH: Cell<u32> = const { Cell::new(0) };
    }

    struct SuppressGuard;

    impl Drop for SuppressGuard {
        fn drop(&mut self) {
            SUPPRESS_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
        }
    }

    pub(super) fn is_suppressed() -> bool {
        SUPPRESS_DEPTH.with(|d| d.get() > 0)
    }

    pub(super) fn with_suppressed<F: FnOnce() -> R, R>(f: F) -> R {
        SUPPRESS_DEPTH.with(|d| d.set(d.get().saturating_add(1)));
        let _guard = SuppressGuard;
        f()
    }
}

#[cfg(feature = "std")]
type HookFn = fn(&str) -> String;

/// Register the global text translation callback once at startup.
#[cfg(feature = "std")]
pub fn set_ui_text_hook(hook: HookFn) {
    let _ = imp::HOOK.set(hook);
}

/// Run `f` without applying the UI text hook inside nested renders.
#[cfg(feature = "std")]
#[allow(dead_code)]
pub fn with_ui_text_hook_suppressed<F: FnOnce() -> R, R>(f: F) -> R {
    imp::with_suppressed(f)
}

/// Translate a full string via the registered hook; returns None when unchanged/unavailable.
pub fn translate_str(text: &str) -> Option<String> {
    #[cfg(feature = "std")]
    {
        if text.is_empty() || imp::is_suppressed() {
            return None;
        }
        let hook = imp::HOOK.get().copied()?;
        Some(hook(text))
    }
    #[cfg(not(feature = "std"))]
    {
        let _ = text;
        None
    }
}

/// Localize a Line before truncation/drawing: whole-line match first, then per-span.
pub fn localize_line_cow<'a>(line: &Line<'a>) -> Cow<'a, Line<'a>> {
    if line.spans.is_empty() {
        return Cow::Borrowed(line);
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
    if let Some(t) = translate_str(full.as_ref())
        && t != full.as_ref()
    {
        let base_style = line
            .spans
            .iter()
            .find(|s| !s.content.trim().is_empty())
            .map(|s| s.style)
            .unwrap_or(line.spans[0].style);
        let mut out = Line::from(Span::styled(t, base_style));
        out.style = line.style;
        out.alignment = line.alignment;
        return Cow::Owned(out);
    }
    let mut changed = false;
    let mut spans = Vec::with_capacity(line.spans.len());
    for sp in &line.spans {
        if let Some(t) = translate_str(sp.content.as_ref())
            && t != sp.content.as_ref()
        {
            changed = true;
            spans.push(Span::styled(t, sp.style));
            continue;
        }
        spans.push(sp.clone());
    }
    if changed {
        let mut out = Line::from(spans);
        out.style = line.style;
        out.alignment = line.alignment;
        Cow::Owned(out)
    } else {
        Cow::Borrowed(line)
    }
}

/// Localize a single Span before truncation/drawing.
pub fn localize_span_cow<'a>(span: &Span<'a>) -> Cow<'a, Span<'a>> {
    if let Some(t) = translate_str(span.content.as_ref())
        && t != span.content.as_ref()
    {
        return Cow::Owned(Span::styled(t, span.style));
    }
    Cow::Borrowed(span)
}

/// Localize a vector of Lines before Paragraph wrapping/layout.
pub fn localize_lines<'a>(lines: Vec<Line<'a>>) -> Vec<Line<'a>> {
    lines
        .into_iter()
        .map(|l| localize_line_cow(&l).into_owned())
        .collect()
}
