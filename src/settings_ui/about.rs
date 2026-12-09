//! About page.

use super::{widgets::*, SettingsView};
use crate::{
    application::{download_progress, platform, updates, DocModal, Document, WhatsNew},
    config,
    gallery_ui::icon,
    i18n::t,
    ui::{accent, px},
};
use gpui::{prelude::*, *};

#[derive(Default)]
enum Check {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Failed(SharedString),
    Available(updates::Update),
}

#[derive(Default)]
pub struct AboutPage {
    check: Option<Check>,
    loading_history: bool,
    dialog: Option<(AnyView, Subscription)>,
}

const CREDITS: [(&str, &str, &str); 10] = [
    ("GPUI", "Apache-2.0", "https://gpui.rs"),
    (
        "gpui-component",
        "Apache-2.0",
        "https://github.com/longbridge/gpui-component",
    ),
    ("Tokio", "MIT", "https://tokio.rs"),
    (
        "reqwest",
        "MIT / Apache-2.0",
        "https://github.com/seanmonstar/reqwest",
    ),
    ("xcap", "MIT", "https://github.com/nashaofu/xcap"),
    (
        "image-rs",
        "MIT / Apache-2.0",
        "https://github.com/image-rs/image",
    ),
    ("serde", "MIT / Apache-2.0", "https://serde.rs"),
    (
        "notify",
        "MIT / Apache-2.0",
        "https://github.com/notify-rs/notify",
    ),
    ("Manrope", "OFL-1.1", "https://manropefont.com"),
    (
        "keyring-rs",
        "MIT",
        "https://github.com/open-source-cooperative/keyring-rs",
    ),
];

/// One line per change, for the small box in the updates card.
fn summary(body: &str) -> String {
    let changelog = updates::extract_changelog(body);
    match updates::notes(&changelog) {
        Some(notes) => notes
            .new
            .iter()
            .chain(&notes.fixes)
            .map(|item| format!("• {item}"))
            .collect::<Vec<_>>()
            .join("\n"),
        None => changelog,
    }
}

fn platform_name() -> &'static str {
    if cfg!(windows) {
        "Windows (GPUI)"
    } else if cfg!(target_os = "macos") {
        "macOS (GPUI)"
    } else {
        "Linux (GPUI)"
    }
}

fn info(label: SharedString, value: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .py(px(11.))
        .child(sm(STONE_400).child(label))
        .child(value)
}

fn opener(id: &'static str, label: SharedString) -> Stateful<Div> {
    sm(STONE_200)
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .py(px(11.))
        .cursor_pointer()
        .hover(|style| style.text_color(rgb(accent().bright)))
        .child(label)
        .child(icon("ChevronRight", STONE_500, 13.))
}

fn site(id: &'static str, glyph: &str, label: SharedString, url: &'static str) -> Stateful<Div> {
    outline_button(id)
        .flex_1()
        .child(icon(glyph, STONE_300, 14.))
        .child(label)
        .on_click(move |_, _, cx| cx.open_url(url))
}

impl SettingsView {
    pub(super) fn about_dialogs(&self) -> Option<AnyView> {
        self.about.dialog.as_ref().map(|(view, _)| view.clone())
    }

    fn present<V: Render + EventEmitter<DismissEvent>>(
        &mut self,
        view: Entity<V>,
        cx: &mut Context<Self>,
    ) {
        let closed = cx.subscribe(&view, |this, _, _: &DismissEvent, cx| {
            this.about.dialog = None;
            cx.notify();
        });
        self.about.dialog = Some((view.into(), closed));
        cx.notify();
    }

    fn read(&mut self, document: Document, cx: &mut Context<Self>) {
        let view = cx.new(|_| DocModal::new(document));
        self.present(view, cx);
    }

    fn check_updates(&mut self, cx: &mut Context<Self>) {
        self.about.check = Some(Check::Checking);
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async { updates::check() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.about.check = Some(match found {
                    Ok(Some(update)) => Check::Available(update),
                    Ok(None) => Check::UpToDate,
                    Err(error) => Check::Failed(error.into()),
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn release_history(&mut self, cx: &mut Context<Self>) {
        if self.about.loading_history {
            return;
        }
        self.about.loading_history = true;
        cx.spawn(async move |this, cx| {
            let releases = cx
                .background_executor()
                .spawn(async { updates::history() })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.about.loading_history = false;
                let view = cx.new(|_| WhatsNew::new(releases));
                this.present(view, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn updates_card(&mut self, settings: &config::Settings, cx: &mut Context<Self>) -> Div {
        if platform::is_packaged() {
            return card(
                Some(t("settings.about.updates")),
                None,
                vec![xs(STONE_500)
                    .py_3()
                    .child(t("settings.about.updateManagedByStore"))
                    .into_any_element()],
            );
        }
        let auto = settings.auto_update;
        let again = |id: &'static str, cx: &mut Context<Self>| {
            outline_button(id)
                .child(t("settings.about.checkForUpdates"))
                .on_click(cx.listener(|this, _, _, cx| this.check_updates(cx)))
        };
        let state = match self.about.check.as_ref() {
            Some(check) => match check {
                Check::Available(update) => Check::Available(update.clone()),
                Check::Failed(error) => Check::Failed(error.clone()),
                Check::Checking => Check::Checking,
                Check::UpToDate => Check::UpToDate,
                Check::Idle => Check::Idle,
            },
            None => updates::pending().map(Check::Available).unwrap_or_default(),
        };
        let status = div().flex().flex_col().gap_2().py_3();
        let line = |message: Div, again: Stateful<Div>| {
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(message.flex_1().min_w_0())
                .child(again)
        };
        let status = match state {
            Check::Idle => status.child(line(div(), again("check-updates", cx))),
            Check::Checking => status.child(xs(STONE_500).child(t("settings.about.checking"))),
            Check::UpToDate => status.child(line(
                xs(EMERALD_400).child(t("settings.about.upToDate")),
                again("check-updates", cx),
            )),
            Check::Failed(error) => status.child(line(
                xs(RED_400).child(format!("{}: {error}", t("settings.about.updateError"))),
                again("check-updates", cx),
            )),
            Check::Available(update) => status
                .child(xs(AMBER_400).child(
                    t("settings.about.versionAvailable").replace("{version}", &update.version),
                ))
                .child(
                    xs(STONE_400)
                        .id("update-notes")
                        .max_h(px(96.))
                        .overflow_y_scroll()
                        .child(summary(&update.body)),
                )
                .map(|status| match updates::progress() {
                    updates::Progress::Downloading(percent) => {
                        status.child(download_progress(percent))
                    }
                    state => status
                        .children(match state {
                            updates::Progress::Failed(error) => Some(
                                xs(RED_400)
                                    .child(format!("{}: {error}", t("settings.about.updateError"))),
                            ),
                            _ => None,
                        })
                        .child(
                            div().flex().justify_end().child(
                                button("apply-update", update.action(), Tone::Primary, true)
                                    .on_click(move |_, _, cx| update.apply(cx)),
                            ),
                        ),
                }),
        };
        card(
            Some(t("settings.about.updates")),
            None,
            vec![
                row(
                    t("settings.about.autoUpdate"),
                    Some(t("settings.about.autoUpdateHint")),
                )
                .child(
                    toggle("auto-update", auto).on_click(cx.listener(move |this, _, _, cx| {
                        this.save(cx, |settings| settings.auto_update = !auto)
                    })),
                )
                .into_any_element(),
                status.into_any_element(),
            ],
        )
    }

    pub(super) fn about_page(
        &mut self,
        settings: &config::Settings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let header = crate::gallery_ui::glass::panel()
            .flex_shrink_0()
            .rounded(px(18.))
            .p_4()
            .flex()
            .items_center()
            .gap_4()
            .child(logo(64.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                text(20., 28., STONE_100)
                                    .font_weight(FontWeight::BOLD)
                                    .child("Shotcove"),
                            )
                            .child(
                                text(11., 16., STONE_300)
                                    .rounded_full()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .bg(rgba(0xffffff14))
                                    .font_weight(FontWeight::BOLD)
                                    .child(format!(
                                        "{} {}",
                                        t("settings.about.versionPrefix"),
                                        updates::VERSION
                                    )),
                            ),
                    )
                    .child(xs(STONE_400).mt_1().child(t("settings.about.description"))),
            );
        let facts = card(
            None,
            None,
            vec![
                info(
                    t("settings.about.developer"),
                    sm(STONE_200).child("Alperen Çetin (xacnio)"),
                )
                .into_any_element(),
                info(
                    t("settings.about.platform"),
                    sm(STONE_200).child(platform_name()),
                )
                .into_any_element(),
                info(
                    t("settings.about.license"),
                    sm(STONE_200).child(
                        link("about-license", STONE_200, accent().bright)
                            .underline()
                            .child(t("settings.about.licenseValue"))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.read(Document::License, cx)),
                            ),
                    ),
                )
                .into_any_element(),
            ],
        );
        let documents = card(
            None,
            None,
            vec![
                opener(
                    "release-history",
                    t(if self.about.loading_history {
                        "settings.about.loadingHistory"
                    } else {
                        "settings.about.releaseHistory"
                    }),
                )
                .on_click(cx.listener(|this, _, _, cx| this.release_history(cx)))
                .into_any_element(),
                opener("about-terms", t("settings.about.terms"))
                    .on_click(cx.listener(|this, _, _, cx| this.read(Document::Terms, cx)))
                    .into_any_element(),
                opener("about-privacy", t("settings.about.privacy"))
                    .on_click(cx.listener(|this, _, _, cx| this.read(Document::Privacy, cx)))
                    .into_any_element(),
            ],
        );
        let links = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(site(
                        "about-github",
                        "SettingsGithub",
                        t("settings.about.github"),
                        "https://github.com/xacnio",
                    ))
                    .child(
                        outline_button("about-support")
                            .flex_1()
                            .border_color(alpha(0xffb900, 35))
                            .child("☕")
                            .child(t("settings.about.supportDev"))
                            .on_click(|_, _, cx| cx.open_url("https://buymeacoffee.com/xacnio")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(site(
                        "about-repo",
                        "SettingsRepo",
                        t("settings.about.repo"),
                        "https://github.com/xacnio/shotcove",
                    ))
                    .child(site(
                        "about-issues",
                        "SettingsIssue",
                        t("settings.about.issues"),
                        "https://github.com/xacnio/shotcove/issues",
                    )),
            );
        let credit = |index: usize| {
            let (name, license, url) = CREDITS[index];
            div()
                .id(("credit", index))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px(px(10.))
                .py(px(7.))
                .rounded(px(10.))
                .bg(rgba(0xffffff0a))
                .cursor_pointer()
                .text_color(rgb(STONE_200))
                .hover(|style| style.bg(rgba(0xffffff17)))
                .child(one_line(div()).flex_1().text_size(px(12.)).child(name))
                .child(text(11., 16., STONE_500).flex_shrink_0().child(license))
                .on_click(move |_, _, cx| cx.open_url(url))
        };
        // Percentage widths fail inside flex wrap.
        let column = |first: usize| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children((first..CREDITS.len()).step_by(2).map(credit))
        };
        let credits = card(
            Some(t("settings.about.creditsTitle")),
            None,
            vec![
                xs(STONE_500)
                    .py_2()
                    .child(t("settings.about.creditsDesc"))
                    .into_any_element(),
                div()
                    .py_3()
                    .flex()
                    .gap(px(6.))
                    .child(column(0))
                    .child(column(1))
                    .into_any_element(),
            ],
        );
        vec![
            header.into_any_element(),
            self.updates_card(settings, cx).into_any_element(),
            documents.into_any_element(),
            facts.into_any_element(),
            links.into_any_element(),
            credits.into_any_element(),
        ]
    }
}
