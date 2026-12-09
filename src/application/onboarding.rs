//! First-run wizard. Every choice is saved immediately.

use super::{
    change_settings,
    dialogs::{legal_version, DocModal, Document},
    updates,
};
use crate::ui::accent;
use crate::{
    cloud, config, current_config,
    i18n::{t, tf},
    settings_ui::{self, widgets::*, LinkEditor, ShortcutEditor},
    ui::px,
};
use gpui::{prelude::*, *};

const STEPS: [&str; 7] = [
    "welcome",
    "language",
    "shortcuts",
    "drive",
    "link",
    "startup",
    "finish",
];

pub struct Onboarding {
    step: usize,
    account: cloud::Account,
    connecting: bool,
    drive_error: SharedString,
    document: Option<(Entity<DocModal>, Subscription)>,
    shortcuts: Entity<ShortcutEditor>,
    links: Entity<LinkEditor>,
    _links_changed: Subscription,
}

impl EventEmitter<DismissEvent> for Onboarding {}

fn save(cx: &mut App, change: impl FnOnce(&mut config::Settings)) {
    if let Err(error) = change_settings(cx, change) {
        log::warn!("{error}");
    }
}

fn boxed(label: SharedString, hint: Option<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap_3()
        .rounded_xl()
        .border_1()
        .border_color(rgb(STONE_800))
        .bg(rgb(STONE_900))
        .px_4()
        .py_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(sm(STONE_200).child(label))
                .children(hint.map(|hint| xs(STONE_500).mt(px(2.)).child(hint))),
        )
        .child(control)
}

impl Onboarding {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let links = cx.new(|_| LinkEditor::default());
        // The editor owns the test result dialog.
        let links_changed = cx.observe(&links, |_, _, cx| cx.notify());
        Self {
            step: 0,
            account: cloud::account(),
            connecting: false,
            drive_error: Default::default(),
            document: None,
            shortcuts: cx.new(|_| ShortcutEditor::wizard()),
            links,
            _links_changed: links_changed,
        }
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        save(cx, |settings| {
            settings.onboarded = true;
            settings.accepted_legal_version = legal_version();
            settings.last_seen_version = updates::VERSION.into();
        });
        cx.emit(DismissEvent);
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        self.connecting = true;
        self.drive_error = Default::default();
        let sign_in = cloud::sign_in(None, cx);
        cx.spawn(async move |this, cx| {
            let result = sign_in.await;
            let _ = this.update(cx, |this, cx| {
                this.connecting = false;
                match result {
                    Ok(()) => {
                        this.account = cloud::account();
                        save(cx, |settings| settings.sync_enabled = true);
                    }
                    Err(error) => this.drive_error = error.into(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn read(&mut self, document: Document, cx: &mut Context<Self>) {
        let view = cx.new(|_| DocModal::new(document));
        let closed = cx.subscribe(&view, |this, _, _: &DismissEvent, cx| {
            this.document = None;
            cx.notify();
        });
        self.document = Some((view, closed));
        cx.notify();
    }

    fn drive_step(&self, settings: &config::Settings, cx: &mut Context<Self>) -> Div {
        let sync = settings.sync_enabled;
        let account = &self.account;
        let builtin = config::has_builtin_credentials();
        let column = div().flex().flex_col().gap_3().child(boxed(
            t("onboarding.steps.drive.syncLabel"),
            None,
            toggle("onboarding-sync", sync)
                .on_click(move |_, _, cx| save(cx, |settings| settings.sync_enabled = !sync)),
        ));
        if account.connected {
            let shown = account
                .email
                .clone()
                .or_else(|| account.name.clone())
                .unwrap_or_default();
            return column.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(alpha(0x00bc7d, 30))
                    .bg(alpha(0x00bc7d, 5))
                    .px_4()
                    .py_3()
                    .child(avatar(account.photo.clone(), &shown, 36.))
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                sm(EMERALD_300)
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(tf("onboarding.steps.drive.connected", &[&shown])),
                            )
                            .children(
                                account
                                    .name
                                    .as_ref()
                                    .and(account.email.clone())
                                    .map(|email| xs(STONE_500).child(email)),
                            ),
                    ),
            );
        }
        let enabled = !self.connecting && builtin;
        column.child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .when(!builtin, |column| {
                    column
                        .child(xs(AMBER_400).child(t("settings.advanced.credentialsHintNoBuiltin")))
                })
                .child(
                    button(
                        "onboarding-connect",
                        t(if self.connecting {
                            "onboarding.steps.drive.connecting"
                        } else {
                            "onboarding.steps.drive.connect"
                        }),
                        Tone::Primary,
                        enabled,
                    )
                    .when(enabled, |button| {
                        button.on_click(cx.listener(|this, _, _, cx| this.connect(cx)))
                    }),
                )
                .when(!self.drive_error.is_empty(), |column| {
                    column.child(xs(RED_400).child(self.drive_error.clone()))
                })
                .child(
                    div().flex().child(
                        link("onboarding-skip-drive", STONE_500, STONE_300)
                            .text_size(px(12.))
                            .child(t("onboarding.steps.drive.skip"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.step += 1;
                                cx.notify();
                            })),
                    ),
                ),
        )
    }

    fn step_content(&mut self, settings: &config::Settings, cx: &mut Context<Self>) -> AnyElement {
        match STEPS[self.step] {
            "welcome" => div()
                .flex()
                .justify_center()
                .py_4()
                .child(logo(80.))
                .into_any_element(),
            "language" => card(
                None,
                None,
                vec![settings_ui::language_choice(&settings.language).into_any_element()],
            )
            .into_any_element(),
            "shortcuts" => self.shortcuts.clone().into_any_element(),
            "drive" => self.drive_step(settings, cx).into_any_element(),
            "link" => self.links.clone().into_any_element(),
            "startup" => {
                let (autostart, admin) = (settings.autostart, settings.run_as_admin);
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(boxed(
                        t("settings.record.startWithWindows"),
                        None,
                        toggle("onboarding-autostart", autostart).on_click(move |_, _, cx| {
                            save(cx, |settings| settings.autostart = !autostart)
                        }),
                    ))
                    .when(cfg!(windows), |column| {
                        column.child(boxed(
                            t("settings.admin.runAsAdmin"),
                            Some(t("settings.admin.runAsAdminHint")),
                            toggle("onboarding-admin", admin).on_click(move |_, _, cx| {
                                save(cx, |settings| settings.run_as_admin = !admin)
                            }),
                        ))
                    })
                    .into_any_element()
            }
            _ => {
                let legal = |id: &'static str, document: Document| {
                    link(id, STONE_500, STONE_300)
                        .underline()
                        .child(document.title())
                };
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .py_4()
                    .child(div().text_size(px(36.)).line_height(px(40.)).child("🎉"))
                    .child(
                        xs(STONE_500)
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap_1()
                            .child(t("onboarding.legalNotice"))
                            .child(legal("onboarding-terms", Document::Terms).on_click(
                                cx.listener(|this, _, _, cx| this.read(Document::Terms, cx)),
                            ))
                            .child("&")
                            .child(legal("onboarding-privacy", Document::Privacy).on_click(
                                cx.listener(|this, _, _, cx| this.read(Document::Privacy, cx)),
                            )),
                    )
                    .into_any_element()
            }
        }
    }
}

impl Render for Onboarding {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = current_config();
        let step = self.step;
        let key = STEPS[step];
        let first = step == 0;
        let last = step == STEPS.len() - 1;
        let content = self.step_content(&settings, cx);
        let progress = (0..STEPS.len()).map(|index| {
            div()
                .h(px(2.))
                .flex_1()
                .rounded_full()
                .bg(rgb(if index < step {
                    accent().base
                } else if index == step {
                    accent().bright
                } else {
                    STONE_800
                }))
        });
        let card = div()
            .w(px(560.))
            .max_h(relative(0.88))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(22.))
            .border_1()
            .border_color(rgba(0xffffff1f))
            .bg(rgb(STONE_950))
            .shadow_2xl()
            .occlude()
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_start()
                    .justify_between()
                    .px_6()
                    .pt_6()
                    .pb_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                text(18., 22., STONE_100)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t(&format!("onboarding.steps.{key}.title"))),
                            )
                            .child(
                                xs(STONE_500)
                                    .child(tf("onboarding.stepOf", &[&(step + 1), &STEPS.len()])),
                            ),
                    )
                    .child(
                        xs(STONE_600)
                            .id("onboarding-skip")
                            .mt(px(2.))
                            .rounded_lg()
                            .px(px(10.))
                            .py(px(6.))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(STONE_800)).text_color(rgb(STONE_400)))
                            .child(t("onboarding.skip"))
                            .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .px_6()
                    .pb_4()
                    .children(progress),
            )
            .child(
                div()
                    .id(("onboarding-body", step))
                    .flex_shrink()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .px_6()
                            .pb_2()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                sm(STONE_400)
                                    .line_height(px(23.))
                                    .child(t(&format!("onboarding.steps.{key}.body"))),
                            )
                            .child(content),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_6()
                    .py_4()
                    .border_t_1()
                    .border_color(alpha(STONE_800, 60))
                    .child(
                        button(
                            "onboarding-back",
                            t("onboarding.back"),
                            Tone::Default,
                            !first,
                        )
                        .when(!first, |button| {
                            button.on_click(cx.listener(|this, _, _, cx| {
                                this.step -= 1;
                                cx.notify();
                            }))
                        }),
                    )
                    .child(
                        button(
                            "onboarding-next",
                            t(if last {
                                "onboarding.finish"
                            } else {
                                "onboarding.next"
                            }),
                            Tone::Primary,
                            true,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if last {
                                this.finish(cx);
                            } else {
                                this.step += 1;
                                cx.notify();
                            }
                        })),
                    ),
            );
        let tests = LinkEditor::test_dialog(&self.links, cx);
        dialog("onboarding", 85, card, None)
            .p_0()
            .children(tests)
            .children(self.document.as_ref().map(|(view, _)| view.clone()))
    }
}
