//! Legal, What's New, update and macOS permission dialogs.

use super::{local, updates};
use crate::ui::accent;
use crate::{
    gallery_ui::icon,
    i18n::{self, t},
    settings_ui::widgets::*,
    ui::px,
};
use gpui::{prelude::*, *};
use gpui_component::text::{TextView, TextViewStyle};
use std::collections::HashMap;

// Legal documents

#[derive(Clone, Copy, PartialEq)]
pub enum Document {
    Terms,
    Privacy,
    License,
}

impl Document {
    fn source(self) -> String {
        match self {
            Self::Terms => include_str!("../../TERMS.md"),
            Self::Privacy => include_str!("../../PRIVACY.md"),
            Self::License => include_str!("../../LICENSE"),
        }
        .replace("\r\n", "\n")
    }

    pub fn title(self) -> SharedString {
        t(match self {
            Self::Terms => "settings.about.terms",
            Self::Privacy => "settings.about.privacy",
            Self::License => "settings.about.license",
        })
    }

    /// The date of the "Last updated" line.
    fn updated(self) -> Option<String> {
        regex::Regex::new(r"\*Last updated:\s*(.+?)\*")
            .ok()?
            .captures(&self.source())
            .map(|found| found[1].to_owned())
    }

    /// The body without the heading and date line.
    fn body(self) -> String {
        let source = self.source();
        if self == Self::License {
            return source.trim().to_owned();
        }
        let body = match source.split_once('\n') {
            Some((first, rest)) if first.starts_with("# ") => rest,
            _ => &source,
        };
        let footer = regex::Regex::new(r"\n---\s*\n\*Last updated:.*\*\s*$").expect("footer");
        footer.replace(body, "").trim().to_owned()
    }
}

/// Bump to require accepting the documents again.
pub fn legal_version() -> String {
    let date = |document: Document| document.updated().unwrap_or_else(|| "null".into());
    format!("{}|{}", date(Document::Terms), date(Document::Privacy))
}

// Machine translation

/// The translated view of one text.
#[derive(Default)]
struct Translation {
    shown: Option<SharedString>,
    busy: bool,
}

/// Shows the original, or translates it.
fn toggle_translation<V: 'static>(
    view: &mut V,
    at: impl Fn(&mut V) -> &mut Translation + 'static,
    source: String,
    cx: &mut Context<V>,
) {
    let translation = at(view);
    if translation.shown.take().is_some() || translation.busy {
        cx.notify();
        return;
    }
    translation.busy = true;
    cx.notify();
    let language = i18n::language();
    cx.spawn(async move |this, cx| {
        let translated = cx
            .background_executor()
            .spawn(async move { updates::translate(&source, language) })
            .await;
        let _ = this.update(cx, |this, cx| {
            let translation = at(this);
            translation.busy = false;
            translation.shown = Some(translated.into());
            cx.notify();
        });
    })
    .detach();
}

fn translate_link(translation: &Translation, id: impl Into<ElementId>) -> Option<Stateful<Div>> {
    (i18n::language() != "en").then(|| {
        let label = t(if translation.busy {
            "legal.translating"
        } else if translation.shown.is_some() {
            "legal.showOriginal"
        } else {
            "legal.translate"
        });
        xs(accent().bright)
            .id(id)
            .cursor_pointer()
            .hover(|style| style.text_color(rgb(accent().soft)))
            .when(translation.busy, |link| link.opacity(0.5))
            .child(label)
    })
}

fn machine_note(translation: &Translation) -> Option<Div> {
    translation.shown.is_some().then(|| {
        xs(STONE_500)
            .italic()
            .mb_3()
            .child(t("legal.machineTranslated"))
    })
}

fn markdown(
    id: impl Into<ElementId>,
    text: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let style = TextViewStyle {
        heading_base_font_size: px(14.),
        is_dark: true,
        ..Default::default()
    }
    .heading_font_size(|_, _| px(16.));
    sm(STONE_300).line_height(px(23.)).child(
        TextView::markdown(id, text, window, cx)
            .style(style)
            .selectable(true),
    )
}

/// What the translate link works on.
fn translatable(changelog: &str) -> String {
    match updates::notes(changelog) {
        Some(notes) => notes
            .new
            .iter()
            .chain(&notes.fixes)
            .map(|item| format!("- {item}"))
            .collect::<Vec<_>>()
            .join("\n"),
        None => changelog.to_owned(),
    }
}

fn note_group(label: SharedString, color: u32, items: &[String]) -> Option<Div> {
    let rows = items.iter().map(|item| {
        div()
            .flex()
            .gap_2()
            .child(sm(STONE_500).flex_shrink_0().child("•"))
            .child(sm(STONE_300).flex_1().min_w_0().child(item.clone()))
    });
    (!items.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .px(px(14.))
            .py(px(11.))
            .rounded(px(14.))
            .bg(rgba(0xffffff0b))
            .child(
                div().flex().mb(px(2.)).child(
                    text(11., 16., color)
                        .px(px(9.))
                        .py(px(1.))
                        .rounded_full()
                        .bg(alpha(color, 16))
                        .font_weight(FontWeight::BOLD)
                        .child(label),
                ),
            )
            .children(rows)
    })
}

/// Grouped notes, or the text as written.
fn release_notes(
    id: impl Into<ElementId>,
    changelog: &str,
    translation: &Translation,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let Some(mut notes) = updates::notes(changelog) else {
        let content = translation
            .shown
            .clone()
            .unwrap_or_else(|| changelog.to_owned().into());
        return markdown(id, content, window, cx);
    };
    if let Some(translated) = &translation.shown {
        let mut lines = translated
            .lines()
            .map(|line| line.trim_start_matches("- ").to_owned());
        for item in notes.new.iter_mut().chain(&mut notes.fixes) {
            if let Some(line) = lines.next() {
                *item = line;
            }
        }
    }
    let groups = div().flex().flex_col().gap_2();
    if notes == updates::Notes::default() {
        return groups
            .child(sm(STONE_400).child(local("Minor improvements", "Küçük iyileştirmeler")));
    }
    groups
        .children(note_group(
            local("New", "Yeni"),
            accent().bright,
            &notes.new,
        ))
        .children(note_group(
            local("Fixes", "Düzeltmeler"),
            EMERALD_400,
            &notes.fixes,
        ))
}

fn scroll_body(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink()
        .min_h_0()
        .overflow_y_scroll()
        .px_6()
        .py_4()
}

fn cross(id: &'static str) -> Stateful<Div> {
    link(id, STONE_500, STONE_300)
        .text_size(px(18.))
        .line_height(relative(1.))
        .child("✕")
}

fn wide_button(id: &'static str, label: SharedString) -> Stateful<Div> {
    button(id, label, Tone::Primary, true).w_full()
}

pub struct DocModal {
    document: Document,
    translation: Translation,
}

impl EventEmitter<DismissEvent> for DocModal {}

impl DocModal {
    pub fn new(document: Document) -> Self {
        Self {
            document,
            translation: Default::default(),
        }
    }
}

impl Render for DocModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document;
        let body = document.body();
        let text: SharedString = self
            .translation
            .shown
            .clone()
            .unwrap_or_else(|| body.clone().into());
        let translate = translate_link(&self.translation, "legal-translate").map(|translate| {
            translate.on_click(cx.listener(move |this, _, _, cx| {
                toggle_translation(this, |this| &mut this.translation, document.body(), cx)
            }))
        });
        let content = if document == Document::License {
            text_block(text)
        } else {
            markdown(("legal-text", document as usize), text, window, cx)
        };
        let view = cx.entity().downgrade();
        let card = dialog_card(560.)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_6()
                    .py_4()
                    .border_b_1()
                    .border_color(rgb(STONE_800))
                    .child(
                        div().child(text_title(document.title())).children(
                            document
                                .updated()
                                .map(|date| xs(STONE_500).mt(px(2.)).child(date)),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .children(translate)
                            .child(
                                cross("legal-close")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                            ),
                    ),
            )
            .child(
                scroll_body("legal-body")
                    .children(machine_note(&self.translation))
                    .child(content),
            );
        dialog(
            "legal-modal",
            85,
            card,
            Some(Box::new(move |_, cx| {
                let _ = view.update(cx, |_, cx| cx.emit(DismissEvent));
            })),
        )
    }
}

fn text_title(title: SharedString) -> Div {
    text(16., 24., STONE_100)
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

/// The license is plain text, shown as it is.
fn text_block(content: SharedString) -> Div {
    xs(STONE_400).font_family("Consolas").child(content)
}

pub struct LegalUpdate {
    tab: Document,
    translations: [Translation; 2],
}

impl EventEmitter<DismissEvent> for LegalUpdate {}

impl Default for LegalUpdate {
    fn default() -> Self {
        Self {
            tab: Document::Terms,
            translations: Default::default(),
        }
    }
}

impl Render for LegalUpdate {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tab;
        let index = tab as usize;
        let translation = &self.translations[index];
        let content: SharedString = translation
            .shown
            .clone()
            .unwrap_or_else(|| tab.body().into());
        let note = machine_note(translation);
        let translate = translate_link(translation, "legal-update-translate").map(|translate| {
            translate.on_click(cx.listener(move |this, _, _, cx| {
                toggle_translation(
                    this,
                    move |this| &mut this.translations[index],
                    tab.body(),
                    cx,
                )
            }))
        });
        let tabs = [Document::Terms, Document::Privacy].map(|document| {
            let active = document == tab;
            xs(if active { STONE_950 } else { STONE_400 })
                .id(("legal-tab", document as usize))
                .rounded_lg()
                .px_3()
                .py(px(6.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .bg(rgb(if active { accent().base } else { STONE_800 }))
                .child(document.title())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = document;
                    cx.notify();
                }))
        });
        let card = dialog_card(560.)
            .child(
                div()
                    .px_6()
                    .pt_6()
                    .pb_3()
                    .child(
                        text(18., 28., STONE_100)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("legalUpdate.title")),
                    )
                    .child(sm(STONE_400).mt_1().child(t("legalUpdate.body"))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_6()
                    .child(div().flex().gap(px(6.)).children(tabs))
                    .children(translate),
            )
            .child(
                scroll_body("legal-update-body")
                    .children(tab.updated().map(|date| xs(STONE_500).mb_3().child(date)))
                    .children(note)
                    .child(markdown(("legal-update-text", index), content, window, cx)),
            )
            .child(
                div()
                    .px_6()
                    .py_4()
                    .border_t_1()
                    .border_color(alpha(STONE_800, 60))
                    .child(
                        wide_button("legal-accept", t("legalUpdate.accept")).on_click(cx.listener(
                            |_, _, _, cx| {
                                if let Err(error) = super::change_settings(cx, |settings| {
                                    settings.accepted_legal_version = legal_version()
                                }) {
                                    log::warn!("{error}");
                                }
                                cx.emit(DismissEvent);
                            },
                        )),
                    ),
            );
        dialog("legal-update", 85, card, None)
    }
}

pub struct WhatsNew {
    releases: Vec<updates::Release>,
    open: Vec<bool>,
    translations: HashMap<usize, Translation>,
}

impl EventEmitter<DismissEvent> for WhatsNew {}

impl WhatsNew {
    /// `releases` are newest first; only the first one starts open.
    pub fn new(releases: Vec<updates::Release>) -> Self {
        let mut open = vec![false; releases.len()];
        if let Some(first) = open.first_mut() {
            *first = true;
        }
        Self {
            releases,
            open,
            translations: Default::default(),
        }
    }

    fn entry(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let release = &self.releases[index];
        let open = self.open[index];
        let title = release
            .name
            .clone()
            .unwrap_or_else(|| release.version.clone());
        let body = updates::extract_changelog(&release.body);
        let translation = self.translations.entry(index).or_default();
        let content =
            open.then(|| release_notes(("release-text", index), &body, translation, window, cx));
        let note = machine_note(translation);
        let translate = translate_link(translation, ("release-translate", index)).map(|link| {
            link.mb_2().on_click(cx.listener(move |this, _, _, cx| {
                toggle_translation(
                    this,
                    move |this| this.translations.entry(index).or_default(),
                    translatable(&body),
                    cx,
                )
            }))
        });
        div()
            .when(index > 0, |entry| {
                entry.pt_3().border_t_1().border_color(alpha(STONE_800, 70))
            })
            .pb_3()
            .child(
                div()
                    .id(("release", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .py_1()
                    .cursor_pointer()
                    .child(sm(STONE_100).font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(icon(
                        if open { "ChevronUp" } else { "ChevronDown" },
                        STONE_500,
                        15.,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open[index] = !this.open[index];
                        cx.notify();
                    })),
            )
            .when_some(content, |entry, content| {
                entry.child(
                    div()
                        .mt_2()
                        .children(translate)
                        .children(note)
                        .child(content),
                )
            })
    }
}

impl Render for WhatsNew {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries: Vec<Div> = (0..self.releases.len())
            .map(|index| self.entry(index, window, cx))
            .collect();
        let view = cx.entity().downgrade();
        let card = dialog_card(560.)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_6()
                    .py_4()
                    .border_b_1()
                    .border_color(rgb(STONE_800))
                    .child(text_title(t("whatsNew.title")))
                    .child(
                        cross("whats-new-cross")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
            .child(
                scroll_body("whats-new-body")
                    .children(entries)
                    .when(self.releases.is_empty(), |body| {
                        body.child(sm(STONE_500).child(t("settings.about.noHistory")))
                    }),
            )
            .child(
                div()
                    .px_6()
                    .py_4()
                    .border_t_1()
                    .border_color(alpha(STONE_800, 60))
                    .child(
                        wide_button("whats-new-close", t("whatsNew.close"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            );
        dialog(
            "whats-new",
            85,
            card,
            Some(Box::new(move |_, cx| {
                let _ = view.update(cx, |_, cx| cx.emit(DismissEvent));
            })),
        )
    }
}

/// Percentage and bar of a running installation.
pub fn download_progress(percent: u8) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(xs(STONE_400).child(format!("{} {percent}%", t("settings.about.downloading"))))
        .child(
            div()
                .h(px(6.))
                .w_full()
                .rounded_full()
                .bg(rgb(STONE_800))
                .child(
                    div()
                        .h_full()
                        .w(relative(f32::from(percent) / 100.))
                        .rounded_full()
                        .bg(rgb(accent().base)),
                ),
        )
}

pub struct UpdateModal {
    pub update: updates::Update,
    translation: Translation,
}

impl EventEmitter<DismissEvent> for UpdateModal {}

impl UpdateModal {
    pub fn new(update: updates::Update) -> Self {
        Self {
            update,
            translation: Default::default(),
        }
    }
}

impl UpdateModal {
    fn header(&self) -> Div {
        let version = &self.update.version;
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .px_6()
            .pt_6()
            .pb_2()
            .child(logo(48.))
            .child(
                text(18., 26., STONE_100)
                    .font_weight(FontWeight::BOLD)
                    .child(if i18n::language() == "tr" {
                        format!("Shotcove {version} hazır")
                    } else {
                        format!("Shotcove {version} is ready")
                    }),
            )
            .child(
                xs(STONE_500)
                    .flex()
                    .gap_2()
                    .px(px(12.))
                    .py(px(2.))
                    .rounded_full()
                    .bg(rgba(0xffffff12))
                    .child(updates::VERSION)
                    .child("→")
                    .child(
                        div()
                            .text_color(rgb(accent().bright))
                            .font_weight(FontWeight::BOLD)
                            .child(version.clone()),
                    ),
            )
    }

    /// The button turns into the progress bar while installing.
    fn footer(&self, body: String, cx: &mut Context<Self>) -> Div {
        let footer = div().flex().flex_col().gap(px(10.)).px_6().pt_2().pb_4();
        let state = updates::progress();
        if let updates::Progress::Downloading(percent) = state {
            return footer.child(progress_capsule(percent)).child(
                xs(STONE_500).flex().justify_center().child(local(
                    "The app restarts when it is done",
                    "Bitince uygulama yeniden açılacak",
                )),
            );
        }
        let translate = translate_link(&self.translation, "update-translate").map(|link| {
            link.on_click(cx.listener(move |this, _, _, cx| {
                toggle_translation(this, |this| &mut this.translation, translatable(&body), cx)
            }))
        });
        footer
            .children(match state {
                updates::Progress::Failed(error) => {
                    Some(xs(RED_400).child(format!("{}: {error}", t("settings.about.updateError"))))
                }
                _ => None,
            })
            .child(
                button("update-apply", self.update.action(), Tone::Primary, true)
                    .w_full()
                    .h(px(40.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.update.apply(cx);
                        // An installation reports its progress here.
                        if !this.update.installs_itself() {
                            cx.emit(DismissEvent);
                        }
                    })),
            )
            .child(
                div()
                    .flex()
                    .px_1()
                    .map(|row| {
                        if translate.is_some() {
                            row.justify_between()
                        } else {
                            row.justify_center()
                        }
                    })
                    .child(
                        link("update-later", STONE_500, STONE_200)
                            .text_size(px(12.))
                            .child(t("updateModal.later"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .children(translate),
            )
    }
}

impl Render for UpdateModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = updates::extract_changelog(&self.update.body);
        let notes = release_notes("update-text", &body, &self.translation, window, cx);
        let card = dialog_card(420.)
            .rounded(px(22.))
            .bg(linear_gradient(
                170.,
                linear_color_stop(rgb(0x2e2e3a), 0.),
                linear_color_stop(rgb(0x1c1c24), 1.),
            ))
            .child(self.header())
            .child(
                scroll_body("update-body")
                    .children(machine_note(&self.translation))
                    .child(notes),
            )
            .child(self.footer(body, cx));
        dialog("update-modal", 72, card, None)
    }
}

fn progress_capsule(percent: u8) -> Div {
    div()
        .relative()
        .h(px(40.))
        .w_full()
        .rounded_full()
        .bg(rgba(0xffffff14))
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(relative(f32::from(percent) / 100.))
                .rounded_full()
                .bg(rgb(accent().base)),
        )
        .child(
            sm(STONE_100)
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .font_weight(FontWeight::BOLD)
                .child(format!("{} {percent}%", t("settings.about.downloading"))),
        )
}

// macOS Screen Recording permission

pub fn screen_permission(
    checking: bool,
    retry: Stateful<Div>,
    open: Stateful<Div>,
) -> Stateful<Div> {
    let retry = retry
        .rounded_lg()
        .px_3()
        .py(px(6.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(STONE_400))
        .cursor_pointer()
        .hover(|style| style.bg(rgb(STONE_800)).text_color(white()))
        .when(checking, |button| button.opacity(0.5))
        .child(t(if checking {
            "gallery.screenPermission.checking"
        } else {
            "gallery.screenPermission.retry"
        }));
    let open = open
        .rounded_lg()
        .px_3()
        .py(px(6.))
        .text_size(px(12.))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(STONE_950))
        .bg(rgb(accent().base))
        .cursor_pointer()
        .child(t("gallery.screenPermission.openSettings"));
    let card = div()
        .w(px(420.))
        .rounded_2xl()
        .border_1()
        .border_color(alpha(STONE_700, 50))
        .bg(rgb(STONE_900))
        .p_6()
        .shadow_2xl()
        .occlude()
        .child(
            sm(STONE_100)
                .font_weight(FontWeight::BOLD)
                .child(t("gallery.screenPermission.title")),
        )
        .child(
            text(13., 21., STONE_400)
                .mt_2()
                .child(t("gallery.screenPermission.body")),
        )
        .child(
            div()
                .mt_5()
                .flex()
                .justify_end()
                .gap_2()
                .child(retry)
                .child(open),
        );
    dialog("screen-permission", 70, card, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` also exports a `test` macro.
    use core::prelude::v1::test;

    #[test]
    fn legal_documents_are_embedded() {
        assert!(Document::Terms.updated().is_some());
        assert!(Document::Privacy.updated().is_some());
        let version = legal_version();
        assert!(version.contains('|') && !version.contains("null"));
        let terms = Document::Terms.body();
        assert!(!terms.starts_with("# "));
        assert!(!terms.contains("Last updated"));
        assert!(Document::License.body().starts_with("MIT"));
    }
}
