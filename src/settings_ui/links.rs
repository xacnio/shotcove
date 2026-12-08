//! Upload providers: order, keys and custom ones.

use super::widgets::*;
use crate::ui::{accent, tint};
use crate::{
    application, config, current_config, direct_link, engine, gallery_ui::icon, i18n::t, ui::px,
};
use config::{CustomBodyType, CustomMethod, CustomProvider, CustomResponseType};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

struct Builtin {
    id: &'static str,
    name: &'static str,
    /// `None` accepts every format.
    formats: Option<&'static str>,
    /// (setting key, optional)
    key: Option<(&'static str, bool)>,
    hint: &'static str,
    terms: &'static str,
    privacy: &'static str,
}

const BUILTINS: [Builtin; 4] = [
    Builtin {
        id: "prntscr",
        name: "prnt.sc (LightShot)",
        formats: Some("PNG, JPG"),
        key: None,
        hint: "",
        terms: "https://app.prntscr.com/en/terms-of-service.html",
        privacy: "https://app.prntscr.com/en/privacy.html",
    },
    Builtin {
        id: "imgbb",
        name: "ImgBB",
        formats: Some("PNG, JPG, WebP, GIF"),
        key: Some(("imgbb_api_key", false)),
        hint: "api.imgbb.com",
        terms: "https://imgbb.com/tos",
        privacy: "https://imgbb.com/privacy",
    },
    Builtin {
        id: "freeimage",
        name: "Freeimage.host",
        formats: Some("PNG, JPG, WebP"),
        key: Some(("freeimage_api_key", false)),
        hint: "freeimage.host/page/api",
        terms: "https://freeimage.host/tos",
        privacy: "https://freeimage.host/privacy",
    },
    Builtin {
        id: "catbox",
        name: "Catbox.moe",
        formats: None,
        key: Some(("catbox_userhash", true)),
        hint: "",
        terms: "https://catbox.moe/legal.php",
        privacy: "https://catbox.moe/legal.php",
    },
];

fn key_value<'a>(settings: &'a config::Settings, key: &str) -> &'a str {
    match key {
        "imgbb_api_key" => &settings.imgbb_api_key,
        "freeimage_api_key" => &settings.freeimage_api_key,
        _ => &settings.catbox_userhash,
    }
}

fn set_key(settings: &mut config::Settings, key: &str, value: String) {
    match key {
        "imgbb_api_key" => settings.imgbb_api_key = value,
        "freeimage_api_key" => settings.freeimage_api_key = value,
        _ => settings.catbox_userhash = value,
    }
}

/// Saved order, then the rest.
fn order(settings: &config::Settings) -> Vec<String> {
    let known: Vec<&String> = settings
        .direct_link_providers
        .iter()
        .map(|provider| &provider.id)
        .chain(
            settings
                .custom_providers
                .iter()
                .map(|provider| &provider.id),
        )
        .collect();
    let listed = settings
        .provider_order
        .iter()
        .filter(|id| known.contains(id));
    listed
        .chain(
            known
                .iter()
                .copied()
                .filter(|id| !settings.provider_order.contains(id)),
        )
        .cloned()
        .collect()
}

/// Reorders both lists; this is the upload order.
fn reorder(settings: &mut config::Settings, from: usize, to: usize) {
    let mut order = order(settings);
    if from >= order.len() || to >= order.len() || from == to {
        return;
    }
    let moved = order.remove(from);
    order.insert(to, moved);
    let place = |id: &String| order.iter().position(|other| other == id);
    settings
        .direct_link_providers
        .sort_by_key(|provider| place(&provider.id));
    settings
        .custom_providers
        .sort_by_key(|provider| place(&provider.id));
    settings.provider_order = order;
}

fn save(cx: &mut App, change: impl FnOnce(&mut config::Settings)) {
    if let Err(error) = application::change_settings(cx, change) {
        log::warn!("{error}");
    }
}

fn change(cx: &mut App, id: &str, edit: impl FnOnce(&mut CustomProvider)) {
    save(cx, |settings| {
        if let Some(provider) = settings.custom_providers.iter_mut().find(|p| p.id == id) {
            edit(provider);
        }
    })
}

fn word(key: &str) -> SharedString {
    t(&format!("settings.link.custom.{key}"))
}

#[derive(Clone)]
struct Dragged {
    index: usize,
    name: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        sm(STONE_100)
            .font_family("Manrope")
            .px_3()
            .py_1()
            .rounded_lg()
            .border_1()
            .border_color(rgb(accent().base))
            .bg(rgb(STONE_800))
            .child(self.name.clone())
    }
}

fn turn(place: Option<usize>) -> Div {
    let badge = text(11., 16., STONE_600)
        .flex_shrink_0()
        .size(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .font_weight(FontWeight::BOLD);
    match place {
        Some(place) => badge
            .bg(tint(accent().base, 0x33))
            .text_color(rgb(accent().bright))
            .child(place.to_string()),
        None => badge.bg(rgba(0xffffff0d)).child("–"),
    }
}

fn grip(index: usize, name: SharedString) -> Stateful<Div> {
    div()
        .id("grip")
        .flex_shrink_0()
        .px(px(2.))
        .py_1()
        .cursor(CursorStyle::OpenHand)
        .child(icon("SettingsGrip", STONE_600, 14.))
        .on_drag(Dragged { index, name }, |dragged, _, _, cx| {
            cx.new(|_| dragged.clone())
        })
}

struct Answer {
    status: u16,
    headers: SharedString,
    body: SharedString,
}

#[derive(Default)]
pub struct LinkEditor {
    inputs: Inputs,
    shown_keys: HashSet<&'static str>,
    expanded: HashMap<String, bool>,
    menu: Option<(String, &'static str)>,
    testing: HashSet<String>,
    answer: Option<Answer>,
}

impl LinkEditor {
    /// "Test" result dialog, drawn by the host.
    pub fn test_dialog(view: &Entity<Self>, cx: &App) -> Option<Stateful<Div>> {
        let answer = view.read(cx).answer.as_ref()?;
        let ok = answer.status > 0 && answer.status < 300;
        let color = if ok { EMERALD_400 } else { RED_400 };
        let close = view.downgrade();
        let close_outside = close.clone();
        let close = move |cx: &mut App| {
            let _ = close.update(cx, |this, cx| {
                this.answer = None;
                cx.notify();
            });
        };
        let block = |title: &'static str, content: SharedString, color: u32| {
            div().child(xs(STONE_500).mb_1().child(title)).child(
                xs(color)
                    .font_family("Consolas")
                    .rounded_md()
                    .p_3()
                    .bg(rgb(STONE_950))
                    .child(content),
            )
        };
        let card = dialog_card(560.)
            .bg(rgb(STONE_900))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(STONE_800))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                sm(STONE_200)
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("Test Response"),
                            )
                            .child(
                                xs(color)
                                    .font_family("Consolas")
                                    .px(px(6.))
                                    .rounded_md()
                                    .bg(alpha(color, 20))
                                    .child(format!("HTTP {}", answer.status)),
                            ),
                    )
                    .child(
                        link("test-close", STONE_500, STONE_300)
                            .text_size(px(18.))
                            .child("✕")
                            .on_click(move |_, _, cx| close(cx)),
                    ),
            )
            .child(
                div()
                    .id("test-answer")
                    .flex_shrink()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(block(
                        "BODY",
                        if answer.body.is_empty() {
                            "(empty)".into()
                        } else {
                            answer.body.clone()
                        },
                        STONE_300,
                    ))
                    .child(block(
                        "HEADERS",
                        if answer.headers.is_empty() {
                            "(none)".into()
                        } else {
                            answer.headers.clone()
                        },
                        STONE_500,
                    )),
            );
        Some(dialog(
            "test-dialog",
            60,
            card,
            Some(Box::new(move |_, cx| {
                let _ = close_outside.update(cx, |this, cx| {
                    this.answer = None;
                    cx.notify();
                });
            })),
        ))
    }

    fn test(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.testing.insert(id.clone()) {
            return;
        }
        cx.spawn(async move |this, cx| {
            // Debounced save.
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let provider = current_config()
                .custom_providers
                .into_iter()
                .find(|provider| provider.id == id);
            let result = match provider {
                Some(provider) => {
                    cx.background_executor()
                        .spawn(async move {
                            engine::runtime()
                                .block_on(direct_link::test_custom_provider(&provider))
                                .map_err(|error| format!("{error:#}"))
                        })
                        .await
                }
                None => Err("Provider not found".into()),
            };
            let _ = this.update(cx, |this, cx| {
                this.testing.remove(&id);
                this.answer = Some(match result {
                    Ok((status, headers, body)) => Answer {
                        status,
                        headers: headers.into(),
                        body: body.into(),
                    },
                    Err(error) => Answer {
                        status: 0,
                        headers: "".into(),
                        body: error.into(),
                    },
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn builtin(
        &mut self,
        index: usize,
        builtin: &'static Builtin,
        enabled: bool,
        place: Option<usize>,
        settings: &config::Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = builtin.id;
        let formats = builtin
            .formats
            .map(SharedString::from)
            .unwrap_or_else(|| t("settings.link.allFormats"));
        let site = |name: &'static str, label: SharedString, url: &'static str| {
            link(name, STONE_600, STONE_400)
                .underline()
                .child(label)
                .on_click(move |_, _, cx| cx.open_url(url))
        };
        let legal = xs(STONE_600)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(formats)
            .map(|line| {
                if builtin.terms == builtin.privacy {
                    line.child(site("legal", t("settings.link.legal"), builtin.terms))
                } else {
                    line.child(site("terms", t("settings.link.tos"), builtin.terms))
                        .child(site("privacy", t("settings.link.privacy"), builtin.privacy))
                }
            });
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .child(grip(index, builtin.name.into()))
            .child(turn(place))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(sm(if enabled { STONE_100 } else { STONE_500 }).child(builtin.name))
                    .child(legal),
            )
            .child(
                toggle("enabled", enabled).on_click(cx.listener(move |_, _, _, cx| {
                    save(cx, |settings| {
                        if let Some(provider) = settings
                            .direct_link_providers
                            .iter_mut()
                            .find(|provider| provider.id == id)
                        {
                            provider.enabled = !enabled;
                        }
                    })
                })),
            );
        let key = builtin.key.filter(|_| enabled).map(|(key, optional)| {
            let shown = self.shown_keys.contains(key);
            let value = key_value(settings, key).to_owned();
            let input = self.inputs.get(
                key,
                &value,
                t(if optional {
                    "settings.link.userhash"
                } else {
                    "settings.link.apiKey"
                }),
                Kind::Password,
                window,
                cx,
                move |_: &mut Self, value, cx| {
                    application::change_settings_later(cx, key, move |settings| {
                        set_key(settings, key, value.trim().to_owned())
                    })
                },
            );
            let state = input.clone();
            div()
                .mt_2()
                .pl(px(58.))
                .flex()
                .items_center()
                .gap_2()
                .child(field(&input).flex_1().min_w_0())
                .child(
                    outline_button("show-key")
                        .text_size(px(12.))
                        .child(t(if shown {
                            "settings.link.hide"
                        } else {
                            "settings.link.show"
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if !this.shown_keys.remove(key) {
                                this.shown_keys.insert(key);
                            }
                            state.update(cx, |state, cx| state.set_masked(shown, window, cx));
                            cx.notify();
                        })),
                )
                .when(!builtin.hint.is_empty(), |line| {
                    line.child(xs(STONE_600).child(builtin.hint))
                })
        });
        div().flex().flex_col().py_3().child(head).children(key)
    }

    fn text_field(
        &mut self,
        provider: &CustomProvider,
        name: &'static str,
        value: &str,
        placeholder: impl Into<SharedString>,
        kind: Kind,
        set: fn(&mut CustomProvider, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let placeholder: SharedString = placeholder.into();
        let key = format!("{}-{name}", provider.id);
        let id = provider.id.clone();
        let input = self.inputs.get(
            key.clone(),
            value,
            if kind == Kind::Lines {
                SharedString::default()
            } else {
                placeholder.clone()
            },
            kind,
            window,
            cx,
            move |_: &mut Self, value, cx| {
                let id = id.clone();
                application::change_settings_later(cx, key.clone(), move |settings| {
                    if let Some(provider) =
                        settings.custom_providers.iter_mut().find(|p| p.id == id)
                    {
                        set(provider, value);
                    }
                })
            },
        );
        // GPUI cannot shape multi-line placeholders.
        let example = (kind == Kind::Lines && input.read(cx).value().is_empty()).then(|| {
            sm(STONE_600)
                .absolute()
                .top(px(9.))
                .left(px(13.))
                .child(placeholder)
        });
        let boxed = if kind == Kind::Lines {
            lines_field(&input)
        } else {
            field(&input)
        };
        boxed.relative().children(example)
    }

    fn choice(
        &mut self,
        provider: &CustomProvider,
        name: &'static str,
        options: &[SharedString],
        selected: usize,
        set: fn(&mut CustomProvider, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = provider.id.clone();
        let open = self
            .menu
            .as_ref()
            .is_some_and(|(menu, which)| *menu == id && *which == name);
        let menu_id = id.clone();
        select(
            format!("{id}-{name}"),
            options,
            selected,
            open,
            window,
            cx,
            move |this, open, _| this.menu = open.then(|| (menu_id.clone(), name)),
            move |_, index, _, cx| change(cx, &id, |provider| set(provider, index)),
        )
    }

    fn form(
        &mut self,
        provider: &CustomProvider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let line = |title: SharedString| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(xs(STONE_500).flex_shrink_0().w(px(80.)).child(title))
        };
        let methods = [
            CustomMethod::Post,
            CustomMethod::Put,
            CustomMethod::Patch,
            CustomMethod::Get,
        ];
        let method = methods
            .iter()
            .position(|method| *method == provider.method)
            .unwrap_or_default();
        let name = self.text_field(
            provider,
            "name",
            &provider.name,
            word("namePlaceholder"),
            Kind::Line,
            |provider, value| provider.name = value,
            window,
            cx,
        );
        let method = self.choice(
            provider,
            "method",
            &["POST".into(), "PUT".into(), "PATCH".into(), "GET".into()],
            method,
            |provider, index| {
                provider.method = [
                    CustomMethod::Post,
                    CustomMethod::Put,
                    CustomMethod::Patch,
                    CustomMethod::Get,
                ][index]
                    .clone()
            },
            window,
            cx,
        );
        let url = self.text_field(
            provider,
            "url",
            &provider.url,
            "https://api.example.com/upload",
            Kind::Line,
            |provider, value| provider.url = value.trim().to_owned(),
            window,
            cx,
        );
        let bodies = [
            (CustomBodyType::Multipart, "multipart"),
            (CustomBodyType::FormData, "form_data"),
            (CustomBodyType::Json, "json"),
            (CustomBodyType::Binary, "binary"),
        ];
        let bodies = bodies.map(|(body, key)| {
            let active = provider.body_type == body;
            let id = provider.id.clone();
            segment(key, active)
                .child(word(&format!("bodyTypes.{key}")))
                .on_click(cx.listener(move |_, _, _, cx| {
                    let body = body.clone();
                    change(cx, &id, |provider| provider.body_type = body)
                }))
        });
        let mut form = div()
            .border_t_1()
            .border_color(rgba(0xffffff14))
            .px_3()
            .pt(px(10.))
            .pb_3()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(line(word("name")).child(name.flex_1().min_w_0()))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().w(px(96.)).flex_shrink_0().child(method))
                    .child(url.flex_1().min_w_0()),
            )
            .child(line(word("bodyType")).child(track().children(bodies)));
        if provider.body_type != CustomBodyType::Binary {
            let file = self.text_field(
                provider,
                "file_field",
                &provider.file_field,
                "file",
                Kind::Line,
                |provider, value| provider.file_field = value.trim().to_owned(),
                window,
                cx,
            );
            let extra = self.text_field(
                provider,
                "extra_fields",
                &provider.extra_fields,
                "key=value\ntoken=abc123",
                Kind::Lines,
                |provider, value| provider.extra_fields = value,
                window,
                cx,
            );
            form = form
                .child(line(word("fileField")).child(file.w(px(128.))))
                .child(
                    line(word("extraFields"))
                        .items_start()
                        .child(extra.flex_1().min_w_0()),
                );
        }
        let headers = self.text_field(
            provider,
            "headers",
            &provider.headers,
            "Authorization: Bearer token\nX-Api-Key: abc",
            Kind::Lines,
            |provider, value| provider.headers = value,
            window,
            cx,
        );
        let badge = |name: &'static str, label: SharedString, on: bool| {
            xs(if on { accent().soft } else { STONE_500 })
                .id(name)
                .px(px(10.))
                .py(px(3.))
                .rounded_full()
                .font_weight(FontWeight::BOLD)
                .bg(if on {
                    tint(accent().base, 0x33)
                } else {
                    rgba(0xffffff0f)
                })
                .cursor_pointer()
                .child(label)
        };
        let accepted = &provider.accepted_formats;
        let id = provider.id.clone();
        let mut formats = vec![
            badge("all", word("acceptedFormatsHint"), accepted.is_empty()).on_click(cx.listener(
                move |_, _, _, cx| change(cx, &id, |provider| provider.accepted_formats.clear()),
            )),
        ];
        for format in ["png", "jpg", "webp", "gif", "bmp", "avif"] {
            let on = accepted.iter().any(|other| other == format);
            let id = provider.id.clone();
            formats.push(
                badge(format, format.to_ascii_uppercase().into(), on).on_click(cx.listener(
                    move |_, _, _, cx| {
                        change(cx, &id, |provider| {
                            if on {
                                provider.accepted_formats.retain(|other| other != format);
                            } else {
                                provider.accepted_formats.push(format.into());
                            }
                        })
                    },
                )),
            );
        }
        let responses = [
            (CustomResponseType::PlainText, "plain_text"),
            (CustomResponseType::JsonPath, "json_path"),
            (CustomResponseType::Header, "header"),
            (CustomResponseType::Regex, "regex"),
        ];
        let response = responses
            .iter()
            .position(|(kind, _)| *kind == provider.response_type)
            .unwrap_or(1);
        let names = responses
            .each_ref()
            .map(|(_, key)| word(&format!("responseTypes.{key}")));
        let value_name = format!("{}-response_value", provider.id);
        if self.inputs.value(&value_name, cx) != provider.response_value {
            self.inputs
                .show(&value_name, &provider.response_value, window, cx);
        }
        let kind = self.choice(
            provider,
            "response_type",
            &names,
            response,
            |provider, index| {
                provider.response_type = [
                    CustomResponseType::PlainText,
                    CustomResponseType::JsonPath,
                    CustomResponseType::Header,
                    CustomResponseType::Regex,
                ][index]
                    .clone();
                provider.response_value.clear();
            },
            window,
            cx,
        );
        form = form
            .child(
                line(word("headers"))
                    .items_start()
                    .child(headers.flex_1().min_w_0()),
            )
            .child(
                line(word("acceptedFormats")).items_start().child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(formats),
                ),
            )
            .child(line(word("responseType")).child(kind.w(px(144.))));
        if provider.response_type != CustomResponseType::PlainText {
            let value = self.text_field(
                provider,
                "response_value",
                &provider.response_value,
                word(&format!(
                    "responseValuePlaceholder.{}",
                    responses[response].1
                )),
                Kind::Line,
                |provider, value| provider.response_value = value.trim().to_owned(),
                window,
                cx,
            );
            form = form.child(line(word("responseValue")).child(value.flex_1().min_w_0()));
        }
        let testing = self.testing.contains(&provider.id);
        let ready = !provider.url.trim().is_empty() && !testing;
        let (test_id, done_id) = (provider.id.clone(), provider.id.clone());
        form.child(
            div()
                .flex()
                .justify_between()
                .child(
                    button(
                        "test",
                        if testing { "…" } else { "Test" },
                        Tone::Default,
                        ready,
                    )
                    .text_size(px(12.))
                    .when(ready, |button| {
                        button.on_click(
                            cx.listener(move |this, _, _, cx| this.test(test_id.clone(), cx)),
                        )
                    }),
                )
                .child(
                    button("done", word("collapse"), Tone::Default, true)
                        .text_size(px(12.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.expanded.insert(done_id.clone(), false);
                            cx.notify();
                        })),
                ),
        )
    }

    fn custom(
        &mut self,
        index: usize,
        provider: &CustomProvider,
        place: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let expanded = *self
            .expanded
            .entry(provider.id.clone())
            .or_insert_with(|| provider.url.is_empty());
        let enabled = provider.enabled;
        let title: SharedString = if provider.name.is_empty() {
            word("namePlaceholder")
        } else {
            provider.name.clone().into()
        };
        let address = (!provider.url.is_empty()).then(|| {
            let short: String = provider.url.chars().take(40).collect();
            let more = if provider.url.chars().count() > 40 {
                "…"
            } else {
                ""
            };
            let method = format!("{:?}", provider.method).to_ascii_uppercase();
            one_line(xs(STONE_600))
                .font_family("Consolas")
                .child(format!("{method} {short}{more}"))
        });
        let color = match (provider.name.is_empty(), enabled) {
            (true, _) => STONE_600,
            (false, true) => STONE_100,
            (false, false) => STONE_500,
        };
        let (toggle_id, expand_id, remove_id) = (
            provider.id.clone(),
            provider.id.clone(),
            provider.id.clone(),
        );
        let head = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py(px(10.))
            .child(grip(index, title.clone()))
            .child(turn(place))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(one_line(sm(color)).child(title))
                    .children(address),
            )
            .child(
                icon_toggle("expand", "Pencil", 13., expanded, Some(word("edit"))).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.expanded.insert(expand_id.clone(), !expanded);
                        cx.notify();
                    }),
                ),
            )
            .child(
                icon_toggle("delete", "Trash", 13., false, None).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.expanded.remove(&remove_id);
                        for name in [
                            "name",
                            "url",
                            "file_field",
                            "extra_fields",
                            "headers",
                            "response_value",
                        ] {
                            this.inputs.forget(&format!("{remove_id}-{name}"));
                        }
                        save(cx, |settings| {
                            settings
                                .custom_providers
                                .retain(|provider| provider.id != remove_id)
                        })
                    },
                )),
            )
            .child(
                toggle("enabled", enabled).on_click(cx.listener(move |_, _, _, cx| {
                    change(cx, &toggle_id, |provider| provider.enabled = !enabled)
                })),
            );
        let form = expanded.then(|| self.form(provider, window, cx));
        div().flex().flex_col().py_2().child(
            div()
                .flex()
                .flex_col()
                .rounded(px(14.))
                .border_1()
                .border_color(rgba(0xffffff17))
                .bg(rgba(0x00000030))
                .child(head)
                .children(form),
        )
    }
}

impl Render for LinkEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = current_config();
        let mut entries = vec![xs(STONE_500)
            .py_2()
            .child(t("settings.link.hint"))
            .into_any_element()];
        let mut enabled_count = 0;
        for (index, id) in order(&settings).iter().enumerate() {
            let row = if let Some(provider) = settings
                .custom_providers
                .iter()
                .find(|provider| provider.id == *id)
            {
                enabled_count += provider.enabled as usize;
                let place = provider.enabled.then_some(enabled_count);
                self.custom(index, provider, place, window, cx)
            } else {
                let Some(builtin) = BUILTINS.iter().find(|builtin| builtin.id == id) else {
                    continue;
                };
                let enabled = settings
                    .direct_link_providers
                    .iter()
                    .any(|provider| provider.id == *id && provider.enabled);
                enabled_count += enabled as usize;
                let place = enabled.then_some(enabled_count);
                self.builtin(index, builtin, enabled, place, &settings, window, cx)
            };
            entries.push(
                row.id(SharedString::from(id.clone()))
                    .drag_over::<Dragged>(|style, _, _, _| style.bg(alpha(accent().base, 10)))
                    .on_drop(cx.listener(move |_, dragged: &Dragged, _, cx| {
                        let from = dragged.index;
                        save(cx, |settings| reorder(settings, from, index))
                    }))
                    .into_any_element(),
            );
        }
        entries.push(
            div()
                .flex()
                .flex_col()
                .py_3()
                .child(
                    add_button("add-provider", word("add")).on_click(cx.listener(|_, _, _, cx| {
                        save(cx, |settings| {
                            settings.custom_providers.push(CustomProvider {
                                id: format!("custom_{}", chrono::Utc::now().timestamp_millis()),
                                ..Default::default()
                            })
                        })
                    })),
                )
                .into_any_element(),
        );
        card(None, None, entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` also exports a `test` macro.
    use core::prelude::v1::test;

    #[test]
    fn providers_are_listed_and_reordered_as_one_list() {
        let mut settings = config::Settings::default();
        settings.custom_providers.push(CustomProvider {
            id: "custom_a".into(),
            ..Default::default()
        });
        settings.provider_order = vec!["custom_a".into(), "gone".into(), "imgbb".into()];
        assert_eq!(
            order(&settings),
            ["custom_a", "imgbb", "prntscr", "freeimage", "catbox"]
        );
        reorder(&mut settings, 4, 0);
        assert_eq!(
            settings.provider_order,
            ["catbox", "custom_a", "imgbb", "prntscr", "freeimage"]
        );
        let builtins: Vec<_> = settings
            .direct_link_providers
            .iter()
            .map(|provider| provider.id.as_str())
            .collect();
        assert_eq!(builtins, ["catbox", "imgbb", "prntscr", "freeimage"]);
    }
}
