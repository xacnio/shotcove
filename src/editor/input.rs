//! In-place text editing with platform input (dead keys and IME).

use super::{model::*, prefs::Prefs, raster, Editor};
use gpui::{Bounds, ClipboardItem, Context, EntityInputHandler, Pixels, Point, UTF16Selection};
use gpui::{KeyDownEvent, Window};
use std::ops::Range;

pub struct TextEntry {
    /// `None` for a new annotation.
    pub target: Option<u64>,
    op: Op,
    anchor: usize,
    cursor: usize,
    marked: Option<Range<usize>>,
    history: Vec<(String, usize)>,
}

pub fn fitted_width(content: &TextBox) -> f32 {
    raster::text_line(content).width + content.font_size * 0.36
}

impl TextEntry {
    pub fn new(at: Pt, prefs: &Prefs) -> Self {
        let size = prefs.text_font_size;
        let op = Op::new(
            prefs.color.0,
            1.,
            Kind::Text(TextBox {
                text: String::new(),
                x: at.x,
                y: at.y,
                w: size * 0.36,
                h: size * 1.4 + size * 0.36,
                font_size: size,
                font: prefs.font_kind.clone(),
                bg: prefs.text_bg,
                bold: prefs.font_bold,
                italic: prefs.font_italic,
                underline: prefs.font_underline,
                h_align: prefs.text_h_align,
                v_align: prefs.text_v_align,
            }),
        );
        Self {
            target: None,
            op,
            anchor: 0,
            cursor: 0,
            marked: None,
            history: Vec::new(),
        }
    }

    pub fn edit(op: &Op) -> Option<Self> {
        let length = op.text()?.text.len();
        Some(Self {
            target: Some(op.id),
            op: op.clone(),
            anchor: length,
            cursor: length,
            marked: None,
            history: Vec::new(),
        })
    }

    pub fn content(&self) -> &TextBox {
        self.op.text().expect("a text entry holds text")
    }

    fn content_mut(&mut self) -> &mut TextBox {
        match &mut self.op.kind {
            Kind::Text(content) => content,
            _ => unreachable!("a text entry holds text"),
        }
    }

    pub fn text(&self) -> &str {
        &self.content().text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    pub fn preview(&self) -> Op {
        self.op.clone()
    }

    fn replace(&mut self, range: Range<usize>, text: &str) {
        let text = text.replace(['\r', '\n'], " ");
        self.history.push((self.text().to_owned(), self.cursor));
        let new = self.target.is_none();
        let content = self.content_mut();
        content.text.replace_range(range.clone(), &text);
        // New boxes grow with the text; existing ones keep their size.
        if new {
            content.w = fitted_width(content);
        }
        self.cursor = range.start + text.len();
        self.anchor = self.cursor;
        self.marked = None;
        self.op.touch();
    }

    pub fn insert(&mut self, text: &str) {
        self.replace(
            self.marked.clone().unwrap_or_else(|| self.selection()),
            text,
        );
    }

    pub fn move_to(&mut self, at: usize, extend: bool) {
        self.cursor = at.min(self.text().len());
        if !extend {
            self.anchor = self.cursor;
        }
        self.marked = None;
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text().len();
    }

    fn previous(&self, at: usize) -> usize {
        self.text()[..at]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next(&self, at: usize) -> usize {
        at + self.text()[at..].chars().next().map_or(0, char::len_utf8)
    }

    /// Previous word start or next word end.
    fn word(&self, at: usize, forward: bool) -> usize {
        let text = self.text();
        if forward {
            let rest = &text[at..];
            let skipped = rest.len() - rest.trim_start().len();
            at + skipped
                + rest[skipped..]
                    .find(char::is_whitespace)
                    .unwrap_or(rest.len() - skipped)
        } else {
            let head = text[..at].trim_end();
            head.rfind(char::is_whitespace).map_or(0, |i| self.next(i))
        }
    }

    pub fn delete(&mut self, forward: bool, word: bool) {
        let mut range = self.selection();
        if range.is_empty() {
            let at = self.cursor;
            range = match (forward, word) {
                (false, false) => self.previous(at)..at,
                (false, true) => self.word(at, false)..at,
                (true, false) => at..self.next(at),
                (true, true) => at..self.word(at, true),
            };
        }
        if !range.is_empty() {
            self.replace(range, "");
        }
    }

    pub fn arrow(&mut self, forward: bool, word: bool, extend: bool) {
        let selection = self.selection();
        let to = if !extend && !selection.is_empty() {
            if forward {
                selection.end
            } else {
                selection.start
            }
        } else if word {
            self.word(self.cursor, forward)
        } else if forward {
            self.next(self.cursor)
        } else {
            self.previous(self.cursor)
        };
        self.move_to(to, extend);
    }

    pub fn undo(&mut self) {
        if let Some((text, cursor)) = self.history.pop() {
            self.content_mut().text = text;
            if self.target.is_none() {
                let width = fitted_width(self.content());
                self.content_mut().w = width;
            }
            self.cursor = cursor.min(self.text().len());
            self.anchor = self.cursor;
            self.marked = None;
            self.op.touch();
        }
    }

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let count = |to: usize| self.text()[..to].encode_utf16().count();
        count(range.start)..count(range.end)
    }

    fn from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let offset = |units: usize| {
            let mut seen = 0;
            for (at, ch) in self.text().char_indices() {
                if seen >= units {
                    return at;
                }
                seen += ch.len_utf16();
            }
            self.text().len()
        };
        offset(range.start)..offset(range.end)
    }
}

impl Editor {
    /// Editing keys; printable characters come from the input handler.
    pub(super) fn text_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let (control, shift) = (modifiers.control || modifiers.platform, modifiers.shift);
        match key {
            "enter" => self.session.commit_text(),
            "escape" => self.session.cancel_text(),
            _ => {
                let Some(entry) = self.session.entry.as_mut() else {
                    return;
                };
                match key {
                    "backspace" => entry.delete(false, control),
                    "delete" => entry.delete(true, control),
                    "left" => entry.arrow(false, control, shift),
                    "right" => entry.arrow(true, control, shift),
                    "home" | "up" => entry.move_to(0, shift),
                    "end" | "down" => entry.move_to(usize::MAX, shift),
                    "a" if control && !modifiers.alt => entry.select_all(),
                    "z" if control && !modifiers.alt => entry.undo(),
                    "c" | "x" if control && !modifiers.alt => {
                        let range = entry.selection();
                        if !range.is_empty() {
                            let text = entry.text()[range].to_owned();
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            if key == "x" {
                                entry.delete(false, false);
                            }
                        }
                    }
                    "v" if control && !modifiers.alt => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            entry.insert(&text);
                        }
                    }
                    _ => return,
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let entry = self.session.entry.as_ref()?;
        let range = entry.from_utf16(&range);
        *adjusted = Some(entry.to_utf16(&range));
        Some(entry.text()[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let entry = self.session.entry.as_ref()?;
        Some(UTF16Selection {
            range: entry.to_utf16(&entry.selection()),
            reversed: entry.cursor < entry.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let entry = self.session.entry.as_ref()?;
        entry.marked.as_ref().map(|range| entry.to_utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if let Some(entry) = self.session.entry.as_mut() {
            entry.marked = None;
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.session.entry.as_mut() else {
            return;
        };
        match range {
            Some(range) => {
                let range = entry.from_utf16(&range);
                entry.replace(range, text);
            }
            None => entry.insert(text),
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.session.entry.as_mut() else {
            return;
        };
        let range = range
            .map(|range| entry.from_utf16(&range))
            .or_else(|| entry.marked.clone())
            .unwrap_or_else(|| entry.selection());
        let start = range.start;
        entry.replace(range, text);
        entry.marked = (!text.is_empty()).then(|| start..start + text.len());
        if let Some(selected) = selected {
            let base = entry.to_utf16(&(start..start)).start;
            let range = entry.from_utf16(&(base + selected.start..base + selected.end));
            entry.anchor = range.start;
            entry.cursor = range.end;
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let entry = self.session.entry.as_ref()?;
        let range = entry.from_utf16(&range);
        let content = entry.content();
        let line = raster::text_line(content);
        let origin = raster::text_origin(content, line.width);
        let from = self.to_window(pt(origin.x + line.caret(range.start), origin.y));
        let to = self.to_window(pt(
            origin.x + line.caret(range.end),
            origin.y + content.font_size,
        ));
        Some(Bounds::from_corners(from, to))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.to_image(point);
        let entry = self.session.entry.as_ref()?;
        let content = entry.content();
        let line = raster::text_line(content);
        let byte = line.byte_at(at.x - raster::text_origin(content, line.width).x);
        Some(entry.to_utf16(&(byte..byte)).start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_moves_by_characters_and_words_and_counts_utf16() {
        let mut entry = TextEntry::new(pt(0., 0.), &Prefs::default());
        entry.insert("çay 😀 son");
        entry.arrow(false, true, false);
        assert_eq!(&entry.text()[entry.cursor()..], "son");
        entry.arrow(false, false, false);
        entry.delete(false, false);
        assert_eq!(entry.text(), "çay  son");
        entry.undo();
        assert_eq!(entry.text(), "çay 😀 son");
        let range = entry.from_utf16(&(4..6));
        assert_eq!(&entry.text()[range.clone()], "😀");
        assert_eq!(entry.to_utf16(&range), 4..6);
        entry.select_all();
        entry.insert("a\nb");
        assert_eq!(entry.text(), "a b");
    }
}
