//! Google Drive settings page.

use super::{widgets::*, SettingsView};
use crate::{
    application, cloud, config,
    gallery_ui::icon,
    i18n::t,
    transfers,
    ui::{accent, px, tint},
};
use gpui::{prelude::*, *};
use std::time::Duration;

#[derive(Default)]
pub struct DrivePage {
    folders_open: bool,
    picker: bool,
    folders: Vec<cloud::Folder>,
    loading: bool,
    connecting: bool,
    mode_open: bool,
    custom: bool,
    /// Hidden until it changes.
    hidden: Option<u64>,
}

impl DrivePage {
    pub fn entered(&mut self) {
        self.folders_open = false;
        self.connecting = cloud::signing_in();
        self.custom = false;
    }
}

fn has_client(settings: &config::Settings) -> bool {
    config::has_builtin_credentials()
        || (!settings.google_client_id.trim().is_empty()
            && !settings.google_client_secret.trim().is_empty())
}

#[derive(Clone, Copy)]
struct Entry<'a> {
    transfer: &'a transfers::Transfer,
    symbol: &'static str,
    color: u32,
}

impl SettingsView {
    fn connect(&mut self, hint: Option<String>, cx: &mut Context<Self>) {
        if !has_client(&crate::current_config()) {
            self.error = Some(t("settings.advanced.credentialsHintNoBuiltin"));
            cx.notify();
            return;
        }
        self.error = None;
        self.drive.connecting = true;
        let sign_in = cloud::sign_in(hint, cx);
        cx.spawn(async move |this, cx| {
            let result = sign_in.await;
            let _ = this.update(cx, |this, cx| {
                this.drive.connecting = false;
                match result {
                    Ok(()) => {
                        this.drive.picker = true;
                        this.load_folders(cx);
                    }
                    Err(error) if !error.is_empty() => this.error = Some(error.into()),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn load_folders(&mut self, cx: &mut Context<Self>) {
        self.drive.loading = true;
        self.drive.folders.clear();
        cx.spawn(async move |this, cx| {
            let folders = cx
                .background_executor()
                .spawn(async { cloud::folders() })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.drive.loading = false;
                this.drive.folders = folders;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn pick_folder(&mut self, name: &str, sync: bool, cx: &mut Context<Self>) {
        let name = name.trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.save(cx, |settings| settings.drive_folder_name = name);
        self.drive.folders_open = false;
        self.drive.picker = false;
        self.inputs.forget("drive-manual");
        if sync {
            cx.spawn(async move |_, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let _ = cx.update(sync_now);
            })
            .detach();
        }
    }

    pub(super) fn drive_page(
        &mut self,
        settings: &config::Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let account = cloud::account();
        let name = account.connected.then(|| {
            account
                .name
                .clone()
                .or_else(|| account.email.clone())
                .map(SharedString::from)
                .unwrap_or_else(|| t("settings.drive.connected_plain"))
        });
        let picture = match &name {
            Some(name) => avatar(account.photo.clone(), name, 44.),
            None => div()
                .flex_shrink_0()
                .size(px(44.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0xffffff12))
                .child(icon("SettingsDrive", STONE_300, 20.)),
        };
        let second = match &name {
            Some(_) => account.name.as_ref().and(account.email.clone()),
            None => None,
        };
        let status_color = if account.connected {
            EMERALD_400
        } else {
            STONE_400
        };
        let identity = div()
            .py_3()
            .flex()
            .items_center()
            .gap_3()
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        one_line(sm(STONE_100))
                            .font_weight(FontWeight::BOLD)
                            .child(name.clone().unwrap_or_else(|| "Google Drive".into())),
                    )
                    .children(second.map(|email| one_line(xs(STONE_500)).child(email))),
            )
            .child(
                xs(status_color)
                    .flex_shrink_0()
                    .rounded_full()
                    .px(px(10.))
                    .py(px(3.))
                    .bg(alpha(status_color, 12))
                    .font_weight(FontWeight::BOLD)
                    .child(t(if account.connected {
                        "settings.drive.connected_plain"
                    } else {
                        "settings.nav.drive.disconnected"
                    })),
            );
        let profile = card(
            None,
            None,
            vec![
                identity.into_any_element(),
                self.account_buttons(&account, cx).into_any_element(),
                xs(STONE_500)
                    .py_3()
                    .child(format!(
                        "{}drive.file{}",
                        t("settings.drive.driveNote_pre"),
                        t("settings.drive.driveNote_post")
                    ))
                    .into_any_element(),
            ],
        );
        let sync = settings.sync_enabled;
        let mut entries = vec![
            row(t("settings.drive.sync"), None)
                .child(
                    toggle("drive-sync", sync).on_click(cx.listener(move |this, _, _, cx| {
                        this.save(cx, |settings| settings.sync_enabled = !sync)
                    })),
                )
                .into_any_element(),
            self.sync_modes(settings, cx).into_any_element(),
            self.folder_name(settings, account.connected, window, cx)
                .into_any_element(),
        ];
        if self.drive.folders_open {
            entries.push(self.folder_list(window, cx).into_any_element());
        }
        if self.drive.picker && account.connected {
            entries.push(self.picker(window, cx).into_any_element());
        }
        vec![
            profile.into_any_element(),
            card(None, None, entries).into_any_element(),
            self.history(cx).into_any_element(),
            self.credentials(settings, window, cx).into_any_element(),
        ]
    }

    fn sync_modes(&self, settings: &config::Settings, cx: &mut Context<Self>) -> Div {
        use config::SyncMode::*;
        let rows = [
            (Full, "full"),
            (LocalFirst, "localFirst"),
            (Manual, "manual"),
        ]
        .map(|(mode, key)| {
            let checked = settings.sync_mode == mode;
            let recommended =
                (key == "localFirst").then(|| t("settings.drive.syncModes.localFirst.recommended"));
            div()
                .id(key)
                .flex()
                .items_start()
                .gap(px(10.))
                .px_3()
                .py(px(9.))
                .rounded(px(14.))
                .border_1()
                .cursor_pointer()
                .map(|tile| {
                    if checked {
                        tile.border_color(tint(accent().base, 0x8c))
                            .bg(tint(accent().base, 0x1f))
                    } else {
                        tile.border_color(rgba(0xffffff17))
                            .hover(|style| style.bg(rgba(0xffffff0d)))
                    }
                })
                .child(radio(checked).mt(px(2.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    xs(STONE_200)
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(t(&format!("settings.drive.syncModes.{key}.label"))),
                                )
                                .children(
                                    recommended.map(|label| text(10., 14., SKY_500).child(label)),
                                ),
                        )
                        .child(
                            text(11., 16., STONE_500)
                                .child(t(&format!("settings.drive.syncModes.{key}.desc"))),
                        ),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let mode = mode.clone();
                    this.save(cx, |settings| settings.sync_mode = mode)
                }))
        });
        div().py_3().flex().flex_col().gap(px(6.)).children(rows)
    }

    fn folder_name(
        &mut self,
        settings: &config::Settings,
        connected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = self.inputs.get(
            "drive-folder",
            &settings.drive_folder_name,
            "Shotcove",
            Kind::Line,
            window,
            cx,
            |this: &mut Self, value, cx| {
                let value = if value.trim().is_empty() {
                    "Shotcove".to_owned()
                } else {
                    value
                };
                this.save_later(cx, "drive_folder_name", move |settings| {
                    settings.drive_folder_name = value
                })
            },
        );
        self.inputs
            .show("drive-folder", &settings.drive_folder_name, window, cx);
        row(t("settings.drive.folderName"), None).child(
            controls()
                .child(field(&name).w(px(128.)))
                .when(connected, |controls| {
                    controls.child(
                        button(
                            "browse-folders",
                            if self.drive.loading && self.drive.folders_open {
                                "…".into()
                            } else {
                                t("settings.drive.browseFolders")
                            },
                            Tone::Default,
                            true,
                        )
                        .text_size(px(12.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.drive.folders_open = true;
                            this.load_folders(cx);
                        })),
                    )
                }),
        )
    }

    fn manual_folder(&mut self, sync: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let input = self.inputs.get(
            "drive-manual",
            "",
            t("settings.drive.postConnect.manualPlaceholder"),
            Kind::Line,
            window,
            cx,
            |_: &mut Self, _, cx| cx.notify(),
        );
        let typed = !self.inputs.value("drive-manual", cx).trim().is_empty();
        div()
            .flex()
            .gap_2()
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "enter" {
                    let name = this.inputs.value("drive-manual", cx);
                    this.pick_folder(&name, sync, cx);
                }
            }))
            .child(field(&input).flex_1())
            .child(
                button(
                    "manual-folder",
                    t("settings.drive.postConnect.manualConfirm"),
                    Tone::Default,
                    typed,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let name = this.inputs.value("drive-manual", cx);
                    this.pick_folder(&name, sync, cx);
                })),
            )
    }

    fn folder_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let rows: Vec<_> = self
            .drive
            .folders
            .iter()
            .enumerate()
            .map(|(index, folder)| {
                let name = folder.name.clone();
                let (note, color) = if folder.is_shotcove {
                    (Some(t("settings.drive.shotcoveBackup")), SKY_400)
                } else {
                    (
                        folder.empty.then(|| t("settings.drive.folderEmpty")),
                        STONE_500,
                    )
                };
                div()
                    .id(("drive-folder-entry", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px(px(10.))
                    .py(px(6.))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgba(0xffffff12)))
                    .child(one_line(xs(STONE_200)).flex_1().child(folder.name.clone()))
                    .children(note.map(|note| text(10., 14., color).child(note)))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_folder(&name, false, cx)))
            })
            .collect();
        let content = if self.drive.loading {
            xs(STONE_500)
                .px(px(10.))
                .py_2()
                .child(t("common.loading"))
                .into_any_element()
        } else if rows.is_empty() {
            xs(STONE_500)
                .px(px(10.))
                .py_2()
                .child(t("settings.drive.noFolders"))
                .into_any_element()
        } else {
            div()
                .id("drive-folder-list")
                .max_h(px(160.))
                .overflow_y_scroll()
                .children(rows)
                .into_any_element()
        };
        div().py_2().child(
            div()
                .rounded(px(14.))
                .border_1()
                .border_color(rgba(0xffffff17))
                .bg(rgba(0x00000030))
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(10.))
                        .py(px(6.))
                        .border_b_1()
                        .border_color(rgba(0xffffff14))
                        .child(xs(STONE_400).child(t("settings.drive.selectFolder")))
                        .child(
                            link("close-folders", STONE_600, STONE_400)
                                .text_size(px(12.))
                                .child("✕")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.drive.folders_open = false;
                                    cx.notify();
                                })),
                        ),
                )
                .child(content)
                .child(
                    div()
                        .border_t_1()
                        .border_color(rgba(0xffffff14))
                        .px(px(10.))
                        .py_2()
                        .child(self.manual_folder(false, window, cx)),
                ),
        )
    }

    fn picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let dismiss = |this: &mut Self, cx: &mut Context<Self>| {
            this.drive.picker = false;
            this.inputs.forget("drive-manual");
            cx.notify();
        };
        let choice = |index: usize,
                      name: SharedString,
                      color: u32,
                      folder: String,
                      badges: Vec<Div>,
                      cx: &mut Context<Self>| {
            div()
                .id(("picker-folder", index))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_4()
                .py(px(10.))
                .border_b_1()
                .border_color(alpha(STONE_800, 60))
                .cursor_pointer()
                .hover(|style| style.bg(alpha(SKY_500, 10)))
                .child(one_line(sm(color)).flex_1().child(name))
                .children(badges)
                .child(xs(SKY_400).child(t("settings.drive.postConnect.use")))
                .on_click(cx.listener(move |this, _, _, cx| this.pick_folder(&folder, true, cx)))
        };
        let content = if self.drive.loading {
            xs(STONE_400)
                .px_4()
                .py_4()
                .child(t("settings.drive.postConnect.loading"))
                .into_any_element()
        } else {
            let folders = self.drive.folders.clone();
            let mut rows = Vec::new();
            for (index, folder) in folders.iter().enumerate() {
                let mut badges = Vec::new();
                if folder.is_shotcove {
                    badges.push(
                        text(10., 14., SKY_400)
                            .rounded_md()
                            .px(px(6.))
                            .bg(alpha(SKY_400, 10))
                            .child(t("settings.drive.shotcoveBackup")),
                    );
                }
                if folder.empty {
                    badges.push(text(10., 14., STONE_500).child(t("settings.drive.folderEmpty")));
                }
                rows.push(choice(
                    index,
                    folder.name.clone().into(),
                    STONE_200,
                    folder.name.clone(),
                    badges,
                    cx,
                ));
            }
            rows.push(choice(
                folders.len(),
                t(if folders.is_empty() {
                    "settings.drive.postConnect.newDefault"
                } else {
                    "settings.drive.postConnect.useDefault"
                }),
                STONE_400,
                "Shotcove".into(),
                Vec::new(),
                cx,
            ));
            div()
                .id("picker-list")
                .max_h(px(208.))
                .overflow_y_scroll()
                .children(rows)
                .into_any_element()
        };
        div().py_1().child(
            div()
                .rounded(px(14.))
                .border_1()
                .border_color(alpha(SKY_500, 30))
                .bg(alpha(SKY_500, 5))
                .overflow_hidden()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(alpha(SKY_500, 20))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    sm(SKY_300)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(t("settings.drive.postConnect.title")),
                                )
                                .child(
                                    xs(STONE_400).child(t("settings.drive.postConnect.subtitle")),
                                ),
                        )
                        .child(
                            link("picker-close", STONE_500, STONE_300)
                                .px_1()
                                .text_size(px(18.))
                                .child("✕")
                                .on_click(cx.listener(move |this, _, _, cx| dismiss(this, cx))),
                        ),
                )
                .child(content)
                .child(
                    div()
                        .border_t_1()
                        .border_color(alpha(SKY_500, 15))
                        .px_4()
                        .py_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            text(11., 16., STONE_500)
                                .child(t("settings.drive.postConnect.manualHint")),
                        )
                        .child(self.manual_folder(true, window, cx)),
                )
                .child(
                    div()
                        .border_t_1()
                        .border_color(alpha(SKY_500, 20))
                        .px_4()
                        .py_2()
                        .flex()
                        .justify_end()
                        .child(
                            link("picker-skip", STONE_500, STONE_300)
                                .text_size(px(12.))
                                .child(t("settings.drive.postConnect.skip"))
                                .on_click(cx.listener(move |this, _, _, cx| dismiss(this, cx))),
                        ),
                ),
        )
    }

    fn account_buttons(&self, account: &cloud::Account, cx: &mut Context<Self>) -> Div {
        let connecting = self.drive.connecting;
        let label = |idle: &str| {
            t(if connecting {
                "settings.drive.connecting"
            } else {
                idle
            })
        };
        let email = account.email.clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .py_3()
            .map(|buttons| {
                if account.connected {
                    buttons
                        .child(
                            button(
                                "drive-disconnect",
                                t("settings.drive.disconnect"),
                                Tone::Danger,
                                true,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.drive.picker = false;
                                this.drive.folders_open = false;
                                cloud::disconnect(cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            button(
                                "drive-reconnect",
                                label("settings.drive.reconnect"),
                                Tone::Primary,
                                !connecting,
                            )
                            .when(!connecting, |button| {
                                button.on_click(cx.listener(move |this, _, _, cx| {
                                    cloud::disconnect(cx);
                                    this.connect(email.clone(), cx);
                                }))
                            }),
                        )
                } else {
                    buttons.child(
                        button(
                            "drive-connect",
                            label("settings.drive.connect"),
                            Tone::Primary,
                            !connecting,
                        )
                        .when(!connecting, |button| {
                            button.on_click(cx.listener(|this, _, _, cx| this.connect(None, cx)))
                        }),
                    )
                }
            })
            .when(connecting, |buttons| {
                buttons.child(
                    button("drive-cancel", t("common.cancel"), Tone::Default, true).on_click(
                        cx.listener(|this, _, _, cx| {
                            cloud::cancel_sign_in();
                            this.drive.connecting = false;
                            cx.notify();
                        }),
                    ),
                )
            })
            .child(
                button(
                    "drive-sync-now",
                    t("settings.drive.syncNow"),
                    Tone::Default,
                    true,
                )
                .on_click(|_, _, cx| cx.defer(sync_now)),
            )
    }

    fn history(&self, cx: &mut Context<Self>) -> Div {
        let version = transfers::version();
        let state = transfers::state();
        let entries: Vec<Entry> = state
            .active
            .iter()
            .map(|transfer| Entry {
                transfer,
                symbol: "↑",
                color: BLUE_400,
            })
            .chain(state.queued.iter().map(|transfer| Entry {
                transfer,
                symbol: "·",
                color: STONE_500,
            }))
            .chain(state.history.iter().take(200).map(|transfer| Entry {
                transfer,
                symbol: if transfer.error.is_some() {
                    "✗"
                } else {
                    "✓"
                },
                color: if transfer.error.is_some() {
                    RED_400
                } else {
                    EMERALD_400
                },
            }))
            .collect();
        let shown = !entries.is_empty() && self.drive.hidden != Some(version);
        let rows = shown.then(|| {
            div()
                .id("transfer-history")
                .max_h(px(192.))
                .overflow_y_scroll()
                .children(entries.iter().map(|entry| {
                    let transfer = entry.transfer;
                    let name = if transfer.file == transfers::SCAN {
                        format!("{} ({}/{})", transfer.file, transfer.sent, transfer.total)
                    } else {
                        transfer.file.clone()
                    };
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .py(px(6.))
                        .child(xs(entry.color).child(entry.symbol))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(one_line(xs(STONE_300)).child(name))
                                .children(
                                    transfer
                                        .error
                                        .clone()
                                        .map(|error| text(11., 15., RED_400).child(error)),
                                ),
                        )
                        .child(
                            text(10., 16., STONE_600)
                                .child(transfer.time.format("%H:%M:%S").to_string()),
                        )
                }))
        });
        let clear = shown.then(|| {
            link("clear-transfers", STONE_500, STONE_200)
                .text_size(px(12.))
                .child(t("settings.drive.clear"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.drive.hidden = Some(version);
                    cx.notify();
                }))
                .into_any_element()
        });
        let content = match rows {
            Some(rows) => div().py_1().child(rows).into_any_element(),
            None => xs(STONE_500)
                .py_3()
                .child(t("settings.drive.noTransfers"))
                .into_any_element(),
        };
        card(
            Some(t("settings.drive.transferHistory")),
            clear,
            vec![content],
        )
    }

    fn credentials(
        &mut self,
        settings: &config::Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let builtin = config::has_builtin_credentials();
        let typed =
            !settings.google_client_id.is_empty() || !settings.google_client_secret.is_empty();
        let custom = !builtin || typed || self.drive.custom;
        let mut entries = vec![xs(STONE_500)
            .py_3()
            .child(t(if builtin {
                "settings.advanced.credentialsHint"
            } else {
                "settings.advanced.credentialsHintNoBuiltin"
            }))
            .into_any_element()];
        if builtin {
            let modes = [
                t("settings.advanced.modeBuiltin"),
                t("settings.advanced.modeCustom"),
            ];
            entries.push(
                row(t("settings.advanced.mode"), None)
                    .child(div().w(px(180.)).flex_shrink_0().child(select(
                        "credentials-mode",
                        &modes,
                        custom as usize,
                        self.drive.mode_open,
                        window,
                        cx,
                        |this, open, _| this.drive.mode_open = open,
                        |this, index, _, cx| {
                            this.drive.custom = index == 1;
                            if index == 0 {
                                this.inputs.forget("client-id");
                                this.inputs.forget("client-secret");
                                this.save(cx, |settings| {
                                    settings.google_client_id.clear();
                                    settings.google_client_secret.clear();
                                });
                            }
                        },
                    )))
                    .into_any_element(),
            );
        }
        if custom {
            let id = self.inputs.get(
                "client-id",
                &settings.google_client_id,
                "xxxx.apps.googleusercontent.com",
                Kind::Line,
                window,
                cx,
                |this: &mut Self, value, cx| {
                    this.save_later(cx, "google_client_id", move |settings| {
                        settings.google_client_id = value
                    })
                },
            );
            let secret = self.inputs.get(
                "client-secret",
                &settings.google_client_secret,
                t("settings.advanced.clientSecretPlaceholder"),
                Kind::Password,
                window,
                cx,
                |this: &mut Self, value, cx| {
                    this.save_later(cx, "google_client_secret", move |settings| {
                        settings.google_client_secret = value
                    })
                },
            );
            entries.push(
                row(t("settings.advanced.clientId"), None)
                    .child(field(&id).w(px(208.)).flex_shrink_0())
                    .into_any_element(),
            );
            entries.push(
                row(t("settings.advanced.clientSecret"), None)
                    .child(field(&secret).w(px(208.)).flex_shrink_0())
                    .into_any_element(),
            );
        }
        card(Some(t("settings.advanced.credentialsTitle")), None, entries)
    }
}

fn sync_now(cx: &mut App) {
    application::with_gallery(cx, |gallery, _, cx| gallery.sync_drive(cx));
}
