//! Tag manager.

use super::{icon, item_ui::tag_color, one_line, text, BACKGROUND, BORDER, MUTED};
use crate::ui::{accent, tint};
use crate::{i18n::t, settings_path, tag::Tag, tag::TagStore, ui::px, Gallery};
use gpui::{prelude::*, *};
use gpui_component::{
    input::{Input, InputEvent, InputState},
    Sizable,
};

const COLORS: [&str; 10] = [
    "#ef4444", "#f97316", "#eab308", "#22c55e", "#14b8a6", "#3b82f6", "#8b5cf6", "#ec4899",
    "#78716c", "#d97706",
];

struct Editing {
    id: String,
    color: String,
    name: Entity<InputState>,
    _subscription: Subscription,
}

/// Edits a copy until Save.
pub(super) struct Editor {
    list: Vec<Tag>,
    name: Entity<InputState>,
    color: &'static str,
    editing: Option<Editing>,
    _subscription: Subscription,
}

/// UUID v4 format.
fn identifier() -> String {
    let mut bytes: [u8; 16] = rand::random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

fn swatches(
    id: &'static str,
    selected: &str,
    size: f32,
    cx: &mut Context<Gallery>,
    choose: fn(&mut Editor, &'static str),
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_1()
        .children(COLORS.into_iter().enumerate().map(|(index, color)| {
            div()
                .id((id, index))
                .size(px(size))
                .rounded_full()
                .border_2()
                .border_color(if color == selected {
                    rgb(0xffffff)
                } else {
                    rgba(0x00000000)
                })
                .bg(tag_color(color))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(editor) = &mut this.view.tag_editor {
                        choose(editor, color);
                        cx.notify();
                    }
                }))
        }))
}

fn small_button(id: (&'static str, usize), glyph: &str, danger: bool) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .cursor_pointer()
        .hover(move |style| {
            style.bg(if danger {
                rgba(0xfb2c3633)
            } else {
                rgb(0x2d2d2d).into()
            })
        })
        .child(icon(glyph, 0x666666, 11.))
}

impl Gallery {
    pub(super) fn open_tag_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(t("gallery.tags.tagName")));
        let subscription =
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.create_tag(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            });
        self.view.tag_editor = Some(Editor {
            list: self.view.tags.clone(),
            name,
            color: COLORS[0],
            editing: None,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn create_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.view.tag_editor else {
            return;
        };
        let name = editor.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        editor.list.push(Tag {
            id: identifier(),
            name,
            color: editor.color.to_owned(),
        });
        editor.color = COLORS[0];
        editor
            .name
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn edit_tag(&mut self, tag: Tag, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx).default_value(tag.name.clone()));
        name.update(cx, |input, cx| input.focus(window, cx));
        let subscription = cx.subscribe(&name, |this, _, event, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.finish_tag_edit(cx);
            }
        });
        if let Some(editor) = &mut self.view.tag_editor {
            editor.editing = Some(Editing {
                id: tag.id,
                color: tag.color,
                name,
                _subscription: subscription,
            });
            cx.notify();
        }
    }

    fn finish_tag_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.view.tag_editor else {
            return;
        };
        let Some(editing) = editor.editing.take() else {
            return;
        };
        let name = editing.name.read(cx).value().trim().to_owned();
        if let Some(tag) = editor.list.iter_mut().find(|tag| tag.id == editing.id) {
            if !name.is_empty() {
                tag.name = name;
            }
            tag.color = editing.color;
        }
        cx.notify();
    }

    /// Escape ends row editing only.
    pub(super) fn cancel_tag_edit(&mut self, window: &mut Window) {
        if let Some(editor) = &mut self.view.tag_editor {
            editor.editing = None;
            self.focus_items(window);
        }
    }

    fn save_tags(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.view.tag_editor.take() else {
            return;
        };
        let directory = settings_path().and_then(|path| Some(path.parent()?.to_owned()));
        if let Some(directory) = directory {
            TagStore::load(directory).save(editor.list);
        }
        self.view.reload();
        cx.notify();
    }

    pub(super) fn tag_editor_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = self.view.tag_editor.as_ref()?;
        let close = cx.listener(|this: &mut Gallery, _: &ClickEvent, _, cx| {
            this.view.tag_editor = None;
            cx.notify();
        });
        let blank = editor.name.read(cx).value().trim().is_empty();
        let rows = editor.list.iter().enumerate().map(|(index, tag)| {
            let group = SharedString::from(format!("tag-row-{index}"));
            let row = div()
                .id(("tag-row", index))
                .group(group.clone())
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px_2()
                .py(px(6.))
                .rounded_lg()
                .hover(|style| style.bg(rgba(0x22222280)));
            match editor.editing.as_ref().filter(|edit| edit.id == tag.id) {
                Some(edit) => row
                    .child(div().flex_shrink_0().w(px(96.)).child(swatches(
                        "edit-color",
                        &edit.color,
                        16.,
                        cx,
                        |editor, color| {
                            if let Some(editing) = &mut editor.editing {
                                editing.color = color.to_owned();
                            }
                        },
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&edit.name).small()),
                    )
                    .child(
                        div()
                            .id("save-tag")
                            .flex_shrink_0()
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(accent().bright))
                            .hover(|style| style.bg(tint(accent().bright, 0x1a)))
                            .child(t("gallery.tags.save"))
                            .on_click(cx.listener(|this, _, _, cx| this.finish_tag_edit(cx))),
                    ),
                None => {
                    let edited = tag.clone();
                    let id = tag.id.clone();
                    row.child(
                        div()
                            .size(px(14.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(tag_color(&tag.color)),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            one_line(div())
                                .text_size(px(13.))
                                .text_color(rgb(0xc8c8c8))
                                .child(tag.name.clone()),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .invisible()
                            .group_hover(group, |style| style.visible())
                            .child(small_button(("edit-tag", index), "Pencil", false).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.edit_tag(edited.clone(), window, cx)
                                }),
                            ))
                            .child(small_button(("delete-tag", index), "Trash", true).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(editor) = &mut this.view.tag_editor {
                                        editor.list.retain(|tag| tag.id != id);
                                        cx.notify();
                                    }
                                }),
                            )),
                    )
                }
            }
        });
        let section = || div().flex_shrink_0().px_5().border_color(rgb(BORDER));
        let dialog = div()
            .id("tag-editor")
            .debug_selector(|| "tag-editor".to_owned())
            .occlude()
            .w(px(420.))
            .max_h(relative(0.8))
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(rgba(0x2d2d2d80))
            .bg(rgb(0x161616))
            .shadow_lg()
            .child(
                section()
                    .flex()
                    .items_center()
                    .justify_between()
                    .py_4()
                    .border_b_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xf5f5f5))
                            .child(t("gallery.tags.manage")),
                    )
                    .child(
                        div()
                            .id("close-tag-editor")
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_lg()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(BORDER)))
                            .child(icon("X", 0x666666, 16.))
                            .on_click(close),
                    ),
            )
            .child(
                div()
                    .id("tag-list")
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_5()
                    .py_3()
                    .when(editor.list.is_empty(), |list| {
                        list.child(
                            div()
                                .py_4()
                                .flex()
                                .justify_center()
                                .text_size(px(12.))
                                .text_color(rgb(0x3d3d3d))
                                .child(t("gallery.tags.noTags")),
                        )
                    })
                    .children(rows),
            )
            .child(
                section()
                    .py_4()
                    .border_t_1()
                    .child(
                        div()
                            .mb_2()
                            .text_size(px(10.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0x3d3d3d))
                            .child(text::upper(&t("gallery.tags.createTag"))),
                    )
                    .child(div().mb_2().child(swatches(
                        "new-color",
                        editor.color,
                        20.,
                        cx,
                        |editor, color| editor.color = color,
                    )))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&editor.name).small()))
                            .child(
                                div()
                                    .id("add-tag")
                                    .debug_selector(|| "add-tag".to_owned())
                                    .px_3()
                                    .py(px(6.))
                                    .rounded_lg()
                                    .bg(rgb(0x2d2d2d))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xe3e3e3))
                                    .map(|button| {
                                        if blank {
                                            button.opacity(0.4)
                                        } else {
                                            button
                                                .cursor_pointer()
                                                .hover(|style| style.bg(rgb(0x3d3d3d)))
                                        }
                                    })
                                    .child("+")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.create_tag(window, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                section()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .py_3()
                    .border_t_1()
                    .child(
                        div()
                            .id("cancel-tags")
                            .px_4()
                            .py(px(6.))
                            .rounded_lg()
                            .cursor_pointer()
                            .text_size(px(13.))
                            .text_color(rgb(MUTED))
                            .hover(|style| style.bg(rgb(BORDER)))
                            .child(t("gallery.tags.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.view.tag_editor = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("save-tags")
                            .debug_selector(|| "save-tags".to_owned())
                            .px_4()
                            .py(px(6.))
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(rgb(accent().base))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(BACKGROUND))
                            .hover(|style| style.bg(rgb(accent().bright)))
                            .child(t("gallery.tags.save"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_tags(cx))),
                    ),
            );
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x000000b3))
                .child(dialog)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn identifiers_are_version_four() {
        let id = super::identifier();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert_ne!(id, super::identifier());
    }
}
