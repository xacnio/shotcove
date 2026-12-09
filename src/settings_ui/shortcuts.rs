//! Shortcut cards for settings and the wizard.

use super::widgets::*;
use crate::ui::accent;
use crate::{
    application, config, current_config,
    gallery_ui::{glass, icon},
    i18n::t,
    ui::px,
};
use config::{ShortcutAction as Action, ShortcutCapture as Capture, ShortcutSlot};
use gpui::{prelude::*, *};
use gpui_component::tooltip::Tooltip;

const ACTIONS: [(Action, &str, &str); 5] = [
    (Action::OpenEditor, "Pencil", "actionOpenEditor"),
    (Action::Save, "SettingsSave", "actionSave"),
    (Action::CopyImage, "Copy", "actionCopyImage"),
    (Action::DirectLink, "Link", "actionDirectLink"),
    (Action::DriveLink, "Cloud", "actionDriveLink"),
];

const CAPTURES: [(Capture, &str, &str); 3] = [
    (Capture::Area, "Crop", "captureArea"),
    (Capture::Window, "Window", "captureWindow"),
    (Capture::Fullscreen, "Maximize", "captureFullscreen"),
];

const ICONS: [(&str, &str); 20] = [
    ("crop", "Crop"),
    ("window", "Window"),
    ("maximize", "Maximize"),
    ("camera", "Camera"),
    ("monitor", "Monitor"),
    ("folder", "Folder"),
    ("link", "Link"),
    ("cloud", "Cloud"),
    ("pencil", "Pencil"),
    ("tag", "Tag"),
    ("gear", "Gear"),
    ("refresh", "Refresh"),
    ("upload", "Upload"),
    ("external", "ExternalLink"),
    ("search", "Search"),
    ("copy", "Copy"),
    ("check", "Check"),
    ("calendar", "Calendar"),
    ("harddrive", "HardDrive"),
    ("layoutgrid", "LayoutGrid"),
];

fn label(key: &str) -> SharedString {
    t(&format!("settings.shortcuts.{key}"))
}

fn default_icon(capture: &Capture) -> &'static str {
    match capture {
        Capture::Area => "crop",
        Capture::Window => "window",
        _ => "maximize",
    }
}

/// Default menu name.
fn auto_label(slot: &ShortcutSlot) -> String {
    let capture = label(match slot.capture {
        Capture::Area => "captureArea",
        Capture::Window => "captureWindow",
        Capture::Fullscreen => "captureFullscreen",
        Capture::FullscreenCurrent => "captureFullscreenCurrent",
    });
    let actions: Vec<_> = slot
        .actions
        .iter()
        .filter_map(|action| ACTIONS.iter().find(|entry| entry.0 == *action))
        .map(|entry| label(entry.2).to_string())
        .collect();
    if actions.is_empty() {
        capture.to_string()
    } else {
        format!("{capture} — {}", actions.join(" + "))
    }
}

/// Editor excludes the direct actions.
fn toggle_action(actions: &mut Vec<Action>, action: Action) {
    if action == Action::OpenEditor {
        let on = actions.contains(&Action::OpenEditor);
        actions.clear();
        if !on {
            actions.push(Action::OpenEditor);
        }
        return;
    }
    actions.retain(|other| *other != Action::OpenEditor);
    match actions.iter().position(|other| *other == action) {
        Some(index) => {
            actions.remove(index);
        }
        None => actions.push(action),
    }
}

/// `physical` is the unshifted key, so Shift+1 is not "!".
fn combo(key: &str, modifiers: Modifiers, physical: Option<char>) -> String {
    let mut parts = Vec::new();
    if modifiers.control {
        parts.push("Ctrl".to_owned());
    }
    if modifiers.alt {
        parts.push("Alt".into());
    }
    if modifiers.shift {
        parts.push("Shift".into());
    }
    if modifiers.platform {
        parts.push(if cfg!(target_os = "macos") {
            "Cmd".into()
        } else {
            "Super".into()
        });
    }
    let named = match key {
        "space" => Some("Space"),
        "up" => Some("Up"),
        "down" => Some("Down"),
        "left" => Some("Left"),
        "right" => Some("Right"),
        "enter" => Some("Enter"),
        "tab" => Some("Tab"),
        "pageup" => Some("PageUp"),
        "pagedown" => Some("PageDown"),
        "home" => Some("Home"),
        "end" => Some("End"),
        "insert" => Some("Insert"),
        _ => None,
    };
    parts.push(match (named, physical) {
        (Some(name), _) => name.into(),
        (None, Some(key)) if key.is_ascii() && !key.is_ascii_control() => {
            key.to_ascii_uppercase().to_string()
        }
        _ if key.len() == 1 => key.to_ascii_uppercase(),
        _ => {
            let mut letters = key.chars();
            letters
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + letters.as_str())
                .unwrap_or_default()
        }
    });
    parts.join("+")
}

#[cfg(windows)]
fn physical_key() -> Option<char> {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
    const SYMBOLS: [(i32, char); 11] = [
        (0xBA, ';'),
        (0xBB, '='),
        (0xBC, ','),
        (0xBD, '-'),
        (0xBE, '.'),
        (0xBF, '/'),
        (0xC0, '`'),
        (0xDB, '['),
        (0xDC, '\\'),
        (0xDD, ']'),
        (0xDE, '\''),
    ];
    // SAFETY: reads the keyboard state of the current thread.
    let down = |code: i32| unsafe { GetKeyState(code) } < 0;
    (0x30..=0x39)
        .chain(0x41..=0x5A)
        .find(|&code| down(code))
        .map(|code| code as u8 as char)
        .or_else(|| {
            SYMBOLS
                .iter()
                .find(|(code, _)| down(*code))
                .map(|(_, key)| *key)
        })
}

#[cfg(not(windows))]
fn physical_key() -> Option<char> {
    None
}

fn new_id() -> String {
    let mut value = chrono::Utc::now().timestamp_micros().unsigned_abs();
    let mut id = Vec::new();
    while value > 0 {
        id.push(std::char::from_digit((value % 36) as u32, 36).unwrap_or('0'));
        value /= 36;
    }
    id.iter().rev().collect()
}

fn color(value: &str) -> Rgba {
    rgb(u32::from_str_radix(value.trim_start_matches('#'), 16).unwrap_or(0x14141e) & 0xffffff)
}

fn preview(template: &config::BgTemplate) -> Div {
    let inset = (template.padding as f32 / 2.2).clamp(6., 38.) / 100.;
    let outer = div()
        .relative()
        .flex_shrink_0()
        .w(px(80.))
        .h(px(48.))
        .rounded_md()
        .overflow_hidden()
        .border_1()
        .border_color(rgb(STONE_700));
    let outer = if template.bg_type == "solid" {
        outer.bg(color(&template.color1))
    } else {
        outer.bg(linear_gradient(
            template.angle,
            linear_color_stop(color(&template.color1), 0.),
            linear_color_stop(color(&template.color2), 1.),
        ))
    };
    outer.child(
        div()
            .absolute()
            .left(px(78. * inset))
            .right(px(78. * inset))
            .top(px(46. * inset))
            .bottom(px(46. * inset))
            .bg(rgb(STONE_200))
            .rounded(px((template.border_radius as f32 / 3.).min(8.)))
            .when(template.shadow, |shot| shot.shadow_md()),
    )
}

fn save(cx: &mut App, change: impl FnOnce(&mut config::Settings)) {
    if let Err(error) = application::change_settings(cx, change) {
        log::warn!("{error}");
    }
}

fn change_slot(cx: &mut App, id: &str, change: impl FnOnce(&mut ShortcutSlot)) {
    save(cx, |settings| {
        if let Some(slot) = settings.shortcuts.iter_mut().find(|slot| slot.id == id) {
            change(slot);
        }
    })
}

#[derive(Default)]
pub struct ShortcutEditor {
    wizard: bool,
    recording: Option<(String, FocusHandle)>,
    menu: Option<String>,
    inputs: Inputs,
}

impl ShortcutEditor {
    pub fn wizard() -> Self {
        Self {
            wizard: true,
            ..Default::default()
        }
    }

    fn hotkey(
        &self,
        slot: &ShortcutSlot,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let recording = self
            .recording
            .as_ref()
            .filter(|(id, focus)| *id == slot.id && focus.is_focused(window))
            .map(|(_, focus)| focus.clone());
        let empty = slot.combo.is_empty();
        let id = slot.id.clone();
        let caps = slot
            .combo
            .split('+')
            .filter(|key| !key.is_empty())
            .map(|key| {
                text(11., 16., STONE_100)
                    .px(px(7.))
                    .py(px(1.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgba(0xffffff24))
                    .bg(rgba(0xffffff14))
                    .font_weight(FontWeight::BOLD)
                    .child(key.to_owned())
            });
        let field = xs(STONE_500)
            .id("hotkey")
            .flex_shrink_0()
            .min_w(px(140.))
            .h(px(34.))
            .px_2()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .rounded_full()
            .border_1()
            .border_color(if recording.is_some() {
                rgb(accent().base)
            } else {
                rgba(0xffffff1c)
            })
            .bg(rgba(0x00000040))
            .cursor_pointer()
            .hover(|style| style.bg(rgba(0x00000066)))
            .map(|field| {
                if empty {
                    field.child(label("hint"))
                } else {
                    field.children(caps)
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus);
                this.recording = Some((id.clone(), focus));
                this.menu = None;
                cx.notify();
            }));
        let Some(focus) = recording else {
            return field;
        };
        let id = slot.id.clone();
        field
            .track_focus(&focus)
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                this.recording = None;
                window.blur();
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                cx.stop_propagation();
                let key = event.keystroke.key.as_str();
                let value = match key {
                    "escape" => None,
                    "backspace" | "delete" => Some(String::new()),
                    _ => Some(combo(key, event.keystroke.modifiers, physical_key())),
                };
                let clearing = value.as_deref() == Some("");
                if let Some(value) = value {
                    change_slot(cx, &id, |slot| slot.combo = value);
                }
                if !clearing {
                    this.recording = None;
                    window.blur();
                }
                cx.notify();
            }))
    }

    fn options(&mut self, slot: &ShortcutSlot, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let selected = slot
            .icon
            .clone()
            .unwrap_or_else(|| default_icon(&slot.capture).into());
        let icons = ICONS.map(|(name, glyph)| {
            let id = slot.id.clone();
            icon_toggle(name, glyph, 14., selected == name, None).on_click(cx.listener(
                move |_, _, _, cx| change_slot(cx, &id, |slot| slot.icon = Some(name.into())),
            ))
        });
        let flag = |name: &'static str,
                    title: SharedString,
                    hint: Option<SharedString>,
                    on: bool,
                    set: fn(&mut ShortcutSlot, bool),
                    cx: &mut Context<Self>| {
            let id = slot.id.clone();
            row(title, hint).child(toggle(name, on).on_click(
                cx.listener(move |_, _, _, cx| change_slot(cx, &id, |slot| set(slot, !on))),
            ))
        };
        let mut entries = vec![
            div()
                .py(px(10.))
                .child(sm(STONE_200).mb(px(6.)).child(label("icon")))
                .child(div().flex().flex_wrap().gap_1().children(icons))
                .into_any_element(),
            flag(
                "multi-monitor",
                label("multiMonitor"),
                None,
                slot.multi_monitor,
                |slot, on| slot.multi_monitor = on,
                cx,
            )
            .into_any_element(),
            flag(
                "show-in-menu",
                label("showInMenu"),
                None,
                slot.show_in_menu,
                |slot, on| slot.show_in_menu = on,
                cx,
            )
            .into_any_element(),
        ];
        if slot.show_in_menu {
            let key = format!("label-{}", slot.id);
            let id = slot.id.clone();
            let input = self.inputs.get(
                key.clone(),
                &slot.label,
                auto_label(slot),
                Kind::Line,
                window,
                cx,
                move |_: &mut Self, value, cx| {
                    let id = id.clone();
                    application::change_settings_later(cx, format!("label-{id}"), move |settings| {
                        if let Some(slot) = settings.shortcuts.iter_mut().find(|slot| slot.id == id)
                        {
                            slot.label = value;
                        }
                    })
                },
            );
            entries.push(div().py(px(10.)).child(field(&input)).into_any_element());
        }
        entries.push(
            flag(
                "custom-background",
                label("customBg"),
                Some(label("customBgHint")),
                slot.bg_template.is_some(),
                |slot, on| slot.bg_template = on.then(config::BgTemplate::default),
                cx,
            )
            .into_any_element(),
        );
        if let Some(template) = &slot.bg_template {
            entries.push(background_row(&slot.id, template).into_any_element());
        }
        let id = slot.id.clone();
        div()
            .w(px(288.))
            .rounded(px(16.))
            .border_1()
            .border_color(rgba(glass::EDGE))
            .bg(rgb(0x20202a))
            .shadow_2xl()
            .p_1()
            .child(
                div()
                    .px_2()
                    .flex()
                    .flex_col()
                    .children(entries.into_iter().enumerate().map(|(index, entry)| {
                        div()
                            .when(index > 0, |line| {
                                line.border_t_1().border_color(rgba(0xffffff14))
                            })
                            .child(entry)
                    })),
            )
            .child(
                xs(RED_400)
                    .id("remove-shortcut")
                    .mt_1()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .justify_center()
                    .rounded_full()
                    .px(px(10.))
                    .py_2()
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .hover(|style| style.bg(alpha(RED_400, 10)))
                    .child(icon("Trash", RED_400, 14.))
                    .child(label("remove"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.menu = None;
                        this.inputs.forget(&format!("label-{id}"));
                        save(cx, |settings| {
                            settings.shortcuts.retain(|slot| slot.id != id)
                        });
                        cx.notify();
                    })),
            )
    }

    fn slot(
        &mut self,
        index: usize,
        slot: &ShortcutSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let captures = CAPTURES.map(|(capture, glyph, key)| {
            let active = slot.capture == capture;
            let id = slot.id.clone();
            let hint = label(key);
            div()
                .id(key)
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .cursor_pointer()
                .map(|button| {
                    if active {
                        button.bg(glass::amber())
                    } else {
                        button.hover(|style| style.bg(rgba(0xffffff17)))
                    }
                })
                .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                .child(icon(
                    glyph,
                    if active { accent().ink } else { STONE_400 },
                    15.,
                ))
                .on_click(cx.listener(move |_, _, _, cx| {
                    let capture = capture.clone();
                    change_slot(cx, &id, |slot| slot.capture = capture)
                }))
        });
        let actions = ACTIONS.map(|(action, glyph, key)| {
            let id = slot.id.clone();
            icon_toggle(
                key,
                glyph,
                15.,
                slot.actions.contains(&action),
                Some(label(key)),
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                let action = action.clone();
                change_slot(cx, &id, |slot| toggle_action(&mut slot.actions, action))
            }))
        });
        let open = self.menu.as_deref() == Some(slot.id.as_str());
        let menu = open.then(|| {
            let view = cx.weak_entity();
            let content = self.options(slot, window, cx);
            popup(window, true, content, move |_, cx| {
                let _ = view.update(cx, |this, cx| {
                    this.menu = None;
                    cx.notify();
                });
            })
        });
        let id = slot.id.clone();
        let more = div()
            .relative()
            .flex_shrink_0()
            .child(
                icon_toggle(
                    "more",
                    "SettingsTune",
                    15.,
                    false,
                    Some(label("moreOptions")),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.menu = (!open).then(|| id.clone());
                    cx.notify();
                })),
            )
            .children(menu);
        div()
            .id(("shortcut", index))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .py(px(10.))
            .child(track().children(captures))
            .child(self.hotkey(slot, window, cx))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(track().children(actions))
                    .child(more),
            )
    }

    fn print_screen(&self, settings: &config::Settings, cx: &mut Context<Self>) -> Div {
        let enabled = settings.printscreen_enabled;
        let header = row(label("printscreen"), Some(label("printscreenHint"))).child(
            toggle("printscreen", enabled).on_click(cx.listener(move |_, _, _, cx| {
                save(cx, |settings| settings.printscreen_enabled = !enabled)
            })),
        );
        let mut entries = vec![header.into_any_element()];
        if enabled {
            let actions = ACTIONS.map(|(action, glyph, key)| {
                icon_toggle(
                    key,
                    glyph,
                    15.,
                    settings.printscreen_actions.contains(&action),
                    Some(label(key)),
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    let action = action.clone();
                    save(cx, |settings| {
                        toggle_action(&mut settings.printscreen_actions, action)
                    })
                }))
            });
            let multi = settings.printscreen_multi_monitor;
            let background = settings.printscreen_bg_template.is_some();
            entries.push(
                div()
                    .py(px(10.))
                    .child(sm(STONE_200).mb(px(6.)).child(label("actionsLabel")))
                    .child(div().flex().child(track().children(actions)))
                    .into_any_element(),
            );
            entries.push(
                row(label("multiMonitor"), None)
                    .child(toggle("printscreen-monitors", multi).on_click(cx.listener(
                        move |_, _, _, cx| {
                            save(cx, |settings| settings.printscreen_multi_monitor = !multi)
                        },
                    )))
                    .into_any_element(),
            );
            entries.push(
                row(label("customBg"), Some(label("customBgHint")))
                    .child(
                        toggle("printscreen-background", background).on_click(cx.listener(
                            move |_, _, _, cx| {
                                save(cx, |settings| {
                                    settings.printscreen_bg_template =
                                        (!background).then(config::BgTemplate::default)
                                })
                            },
                        )),
                    )
                    .into_any_element(),
            );
            if let Some(template) = &settings.printscreen_bg_template {
                entries.push(background_row("printscreen", template).into_any_element());
            }
        }
        card(None, None, entries)
    }
}

fn background_row(slot: &str, template: &config::BgTemplate) -> Div {
    let slot = slot.to_owned();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .py(px(10.))
        .child(preview(template))
        .child(
            outline_button("edit-background")
                .child(label("editInEditor"))
                .on_click(move |_, _, cx| application::edit_bg_template(&slot, cx)),
        )
}

impl Render for ShortcutEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = current_config();
        let enabled = settings.hotkeys_enabled;
        let slots: Vec<_> = settings
            .shortcuts
            .iter()
            .enumerate()
            .map(|(index, slot)| self.slot(index, slot, window, cx))
            .collect();
        let empty = slots
            .is_empty()
            .then(|| xs(STONE_500).py_3().child(label("noSlots")));
        let add = add_button("add-shortcut", label("addShortcut")).on_click(cx.listener(
            |_, _, _, cx| {
                save(cx, |settings| {
                    settings.shortcuts.push(ShortcutSlot {
                        id: new_id(),
                        combo: String::new(),
                        capture: Capture::Area,
                        actions: vec![Action::OpenEditor],
                        show_in_menu: false,
                        label: String::new(),
                        multi_monitor: true,
                        bg_template: None,
                        icon: None,
                    })
                })
            },
        ));
        let hotkeys =
            toggle("hotkeys", enabled).on_click(cx.listener(move |_, _, _, cx| {
                save(cx, |settings| settings.hotkeys_enabled = !enabled)
            }));
        let page = div().flex().flex_col().gap_3();
        if self.wizard {
            let printscreen = settings.printscreen_enabled;
            let slots = slots.into_iter().map(|slot| {
                glass::panel()
                    .rounded(px(16.))
                    .px_3()
                    .child(slot)
                    .into_any_element()
            });
            page.child(card(
                None,
                None,
                vec![
                    row(label("title"), None).child(hotkeys).into_any_element(),
                    row(label("printscreen"), Some(label("printscreenHint")))
                        .child(toggle("printscreen", printscreen).on_click(cx.listener(
                            move |_, _, _, cx| {
                                save(cx, |settings| settings.printscreen_enabled = !printscreen)
                            },
                        )))
                        .into_any_element(),
                ],
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(empty)
                    .children(slots)
                    .child(add),
            )
        } else {
            let mut entries = vec![row(
                application::local("Global shortcuts", "Kısayollar açık"),
                None,
            )
            .child(hotkeys)
            .into_any_element()];
            entries.extend(empty.map(IntoElement::into_any_element));
            entries.extend(slots.into_iter().map(IntoElement::into_any_element));
            entries.push(div().py_3().child(add).into_any_element());
            page.child(card(None, None, entries))
                .child(self.print_screen(&settings, cx))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` also exports a `test` macro.
    use core::prelude::v1::test;

    #[test]
    fn the_editor_excludes_direct_actions_which_combine() {
        let mut actions = vec![Action::OpenEditor];
        toggle_action(&mut actions, Action::CopyImage);
        toggle_action(&mut actions, Action::DirectLink);
        assert_eq!(actions, [Action::CopyImage, Action::DirectLink]);
        toggle_action(&mut actions, Action::CopyImage);
        assert_eq!(actions, [Action::DirectLink]);
        toggle_action(&mut actions, Action::OpenEditor);
        assert_eq!(actions, [Action::OpenEditor]);
        toggle_action(&mut actions, Action::OpenEditor);
        assert!(actions.is_empty());
    }

    #[test]
    fn recorded_combinations_can_be_registered() {
        let modifiers = Modifiers {
            control: true,
            shift: true,
            ..Default::default()
        };
        // GPUI reports Shift+1 as "!" without shift.
        assert_eq!(combo("!", modifiers, Some('1')), "Ctrl+Shift+1");
        assert_eq!(combo("a", Modifiers::default(), None), "A");
        assert_eq!(combo("f12", Modifiers::default(), None), "F12");
        assert_eq!(combo("pageup", modifiers, None), "Ctrl+Shift+PageUp");
        for key in ["1", "space", "up", "f5", "-", "home", "enter"] {
            let combo = combo(key, modifiers, None);
            assert!(
                combo.parse::<global_hotkey::hotkey::HotKey>().is_ok(),
                "{combo}"
            );
        }
    }
}
