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
        let content: SharedString = translation
            .shown
            .clone()
            .unwrap_or_else(|| body.clone().into());
        let note = machine_note(translation);
        let translate = translate_link(translation, ("release-translate", index)).map(|link| {
            link.mb_2().on_click(cx.listener(move |this, _, _, cx| {
                toggle_translation(
                    this,
                    move |this| this.translations.entry(index).or_default(),
                    body.clone(),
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
            .when(open, |entry| {
                entry.child(
                    div()
                        .mt_2()
                        .children(translate)
                        .children(note)
                        .child(markdown(("release-text", index), content, window, cx)),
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

impl Render for UpdateModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = updates::extract_changelog(&self.update.body);
        let content: SharedString = self
            .translation
            .shown
            .clone()
            .unwrap_or_else(|| body.clone().into());
        let translate = translate_link(&self.translation, "update-translate").map(|link| {
            link.mb_2().on_click(cx.listener(move |this, _, _, cx| {
                toggle_translation(this, |this| &mut this.translation, body.clone(), cx)
            }))
        });
        let available =
            t("settings.about.versionAvailable").replace("{version}", &self.update.version);
        let card = dialog_card(480.)
            .child(
                div()
                    .px_6()
                    .pt_6()
                    .pb_3()
                    .child(
                        text(18., 28., STONE_100)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("updateModal.title")),
                    )
                    .child(sm(AMBER_400).mt_1().child(available)),
            )
            .child(
                scroll_body("update-body")
                    .children(translate)
                    .children(machine_note(&self.translation))
                    .child(markdown("update-text", content, window, cx)),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .px_6()
                    .py_4()
                    .border_t_1()
                    .border_color(alpha(STONE_800, 60))
                    .child(
                        outline_button("update-later")
                            .flex_1()
                            .text_size(px(14.))
                            .child(t("updateModal.later"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )
                    .child(
                        sm(STONE_950)
                            .id("update-open")
                            .flex_1()
                            .flex()
                            .justify_center()
                            .rounded_lg()
                            .px(px(14.))
                            .py_2()
                            .font_weight(FontWeight::MEDIUM)
                            .bg(rgb(accent().base))
                            .hover(|style| style.bg(rgb(AMBER_400)))
                            .cursor_pointer()
                            .child(local("Open download page", "İndirme sayfasını aç"))
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.open_url(updates::DOWNLOAD_PAGE);
                                cx.emit(DismissEvent);
                            })),
                    ),
            );
        dialog("update-modal", 85, card, None)
    }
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
