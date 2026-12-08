//! Item actions: context menu, selection, delete, toasts, tags and preview.

use super::{icon, one_line, spinner, text, titlebar, tooltip, Preview};
use crate::ui::accent;
use crate::{
    i18n::{t, tf},
    library::{self, Item},
    ui::px,
    Gallery,
};
use gpui::{prelude::*, *};
use std::{collections::BTreeSet, time::Duration};

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Open,
    Edit,
    Reveal,
    Copy,
    Tags,
    Upload,
    DriveLink,
    DirectLink,
    Download,
    RemoveLocal,
    OpenInDrive,
    Delete,
    Favorite,
}

pub(super) fn favorite_label(remove: bool) -> SharedString {
    if remove {
        crate::application::local("Remove from favourites", "Favorilerden çıkar")
    } else {
        crate::application::local("Add to favourites", "Favorilere ekle")
    }
}

#[derive(Default)]
pub struct State {
    pub selected: BTreeSet<String>,
    menu: Option<(Item, Point<Pixels>)>,
    tagging: Option<(String, Point<Pixels>, Vec<String>)>,
    confirm: Option<Vec<Item>>,
    toast: Option<(SharedString, bool)>,
    toast_task: Option<Task<()>>,
    pub focus: Option<FocusHandle>,
}

enum Outcome {
    Nothing,
    Open(std::path::PathBuf),
    Edit(std::path::PathBuf),
    Reveal(std::path::PathBuf),
    Image(Vec<u8>),
    Text(String),
}

fn perform(action: Action, items: &[Item]) -> anyhow::Result<Outcome> {
    library::run(async {
        let first = items.first().ok_or_else(|| anyhow::anyhow!("No item"))?;
        Ok(match action {
            Action::Open => Outcome::Open(library::ensure_local(first).await?),
            Action::Edit => Outcome::Edit(library::ensure_local(first).await?),
            Action::Reveal => Outcome::Reveal(library::ensure_local(first).await?),
            Action::Copy => {
                let path = library::ensure_local(first).await?;
                let mut png = std::io::Cursor::new(Vec::new());
                crate::thumbnail::decode(&path)?.write_to(&mut png, image::ImageFormat::Png)?;
                Outcome::Image(png.into_inner())
            }
            Action::Download => {
                for item in items {
                    library::ensure_local(item).await?;
                }
                Outcome::Nothing
            }
            Action::RemoveLocal => {
                for item in items {
                    library::delete_local_copy(item)?;
                }
                Outcome::Nothing
            }
            Action::DriveLink | Action::DirectLink => {
                let mut links = Vec::new();
                let mut failure = None;
                for item in items {
                    let link = match (action, &item.drive_id) {
                        (Action::DirectLink, _) => library::direct_link(item).await,
                        (_, Some(id)) => library::drive_link(id).await,
                        (_, None) => continue,
                    };
                    match link {
                        Ok(link) => links.push(link),
                        Err(error) => failure = Some(error),
                    }
                }
                match failure {
                    Some(error) if links.is_empty() => return Err(error),
                    _ => Outcome::Text(links.join("\n")),
                }
            }
            Action::Delete => {
                let mut failure = None;
                for item in items {
                    if let Err(error) = library::delete(item).await {
                        failure = Some(error);
                    }
                }
                match failure {
                    Some(error) => return Err(error),
                    None => Outcome::Nothing,
                }
            }
            Action::Tags | Action::Upload | Action::OpenInDrive | Action::Favorite => {
                Outcome::Nothing
            }
        })
    })
}

impl Gallery {
    pub fn toast(&mut self, message: impl Into<SharedString>, error: bool, cx: &mut Context<Self>) {
        self.items.toast = Some((message.into(), error));
        // Replacing the task cancels the previous timer.
        self.items.toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |this, cx| {
                this.items.toast = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The selection if it contains `item`, else just `item`.
    fn targets(&self, item: &Item) -> Vec<Item> {
        if self.items.selected.len() > 1 && self.items.selected.contains(&item.name) {
            self.selected_items()
        } else {
            vec![item.clone()]
        }
    }

    /// Includes filtered-out items.
    fn selected_items(&self) -> Vec<Item> {
        self.view
            .library
            .items
            .iter()
            .filter(|item| self.items.selected.contains(&item.name))
            .cloned()
            .collect()
    }

    pub fn act(
        &mut self,
        action: Action,
        mut items: Vec<Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.items.menu = None;
        match action {
            Action::Delete => {
                self.items.confirm = (!items.is_empty()).then_some(items);
                cx.notify();
                return;
            }
            Action::Favorite => {
                // Toggle all.
                let favorite = !items.iter().all(Item::is_favorite);
                for item in &items {
                    library::set_favorite(&item.name, favorite);
                }
                self.view.reload();
                cx.notify();
                return;
            }
            Action::Upload => {
                let paths: Vec<_> = items
                    .iter()
                    .filter(|item| item.drive_id.is_none())
                    .filter_map(|item| item.path.clone())
                    .collect();
                self.items.selected.clear();
                if !paths.is_empty() {
                    self.toast(t("gallery.toast.queuing"), false, cx);
                    crate::engine::upload(paths);
                }
                return;
            }
            Action::OpenInDrive => {
                if let Some(link) = items.first().and_then(|item| item.drive_link.as_deref()) {
                    cx.open_url(link);
                }
                return;
            }
            Action::Tags => return,
            Action::Download => items.retain(|item| item.path.is_none()),
            Action::RemoveLocal => {
                items.retain(|item| item.path.is_some() && item.drive_id.is_some())
            }
            Action::DriveLink => items.retain(|item| item.drive_id.is_some()),
            _ => {}
        }
        if items.is_empty() {
            return;
        }
        let bulk = items.len() > 1;
        if bulk {
            self.items.selected.clear();
        }
        let count = items.len();
        match action {
            Action::DriveLink if bulk => {
                self.toast(tf("gallery.toast.driveLinksGetting", &[&count]), false, cx)
            }
            Action::DirectLink if bulk => {
                self.toast(tf("gallery.toast.directLinksGetting", &[&count]), false, cx)
            }
            Action::DirectLink => self.toast(t("gallery.toast.uploading"), false, cx),
            _ if items.iter().any(|item| item.path.is_none())
                && !matches!(action, Action::DriveLink | Action::RemoveLocal) =>
            {
                self.toast(t("gallery.toast.downloading"), false, cx)
            }
            _ => cx.notify(),
        }
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { perform(action, &items) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.finished(action, count, result, cx);
            });
        })
        .detach();
    }

    fn finished(
        &mut self,
        action: Action,
        count: usize,
        result: anyhow::Result<Outcome>,
        cx: &mut Context<Self>,
    ) {
        self.refresh();
        match result {
            Err(error) => {
                let key = if action == Action::Download {
                    "gallery.toast.downloadError"
                } else {
                    "gallery.toast.error"
                };
                self.toast(format!("{} {error:#}", t(key)), true, cx)
            }
            Ok(Outcome::Open(path)) => cx.open_with_system(&path),
            Ok(Outcome::Edit(path)) => self.open_editor(&path, cx),
            Ok(Outcome::Reveal(path)) => cx.reveal_path(&path),
            Ok(Outcome::Image(png)) => {
                cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                    ImageFormat::Png,
                    png,
                )));
                self.toast(t("gallery.toast.copied"), false, cx);
            }
            Ok(Outcome::Text(text)) => {
                let links = text.lines().count();
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                let message = match action {
                    Action::DriveLink if count > 1 => tf("gallery.toast.driveLinksGot", &[&links]),
                    Action::DriveLink => t("gallery.toast.driveLinkCopied"),
                    _ if count > 1 => tf("gallery.toast.directLinksCopied", &[&links]),
                    _ => t("gallery.toast.directLinkCopied"),
                };
                self.toast(message, false, cx);
            }
            Ok(Outcome::Nothing) => {
                let message = t(match action {
                    Action::Download => "gallery.toast.downloaded",
                    Action::RemoveLocal if count > 1 => "gallery.toast.selectedLocalRemoved",
                    Action::RemoveLocal => "gallery.toast.localCopyDeleted",
                    Action::Delete if count > 1 => "gallery.toast.selectedDeleted",
                    _ => "gallery.toast.deleted",
                });
                self.toast(message, false, cx);
            }
        }
        cx.notify();
    }

    fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(items) = self.items.confirm.take() else {
            return;
        };
        let names: BTreeSet<&String> = items.iter().map(|item| &item.name).collect();
        // Move to the neighbour.
        if let Some(preview) = &mut self.preview {
            if names.contains(&preview.name) {
                let all = &self.view.items;
                let at = all.iter().position(|item| item.name == preview.name);
                let next = at.and_then(|at| {
                    all.iter()
                        .skip(at + 1)
                        .chain(all.iter().take(at).rev())
                        .find(|item| !names.contains(&item.name))
                });
                match next {
                    Some(item) => preview.name = item.name.clone(),
                    None => self.preview = None,
                }
            }
        }
        // Removed at once to prevent double picks.
        self.items.selected.retain(|name| !names.contains(name));
        self.images.retain(|path| {
            path.file_name()
                .is_none_or(|name| !names.contains(&name.to_string_lossy().into_owned()))
        });
        self.view
            .drive_files
            .retain(|file| !names.contains(&file.name));
        let count = items.len();
        if count > 1 {
            self.toast(t("gallery.toast.deleting"), false, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { perform(Action::Delete, &items) })
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                let failed = result.is_err();
                this.finished(Action::Delete, count, result, cx);
                if failed {
                    this.list_drive(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn open_menu(
        &mut self,
        item: Item,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_items(window);
        self.items.menu = Some((item, position));
        cx.notify();
    }

    pub(crate) fn focus_items(&self, window: &mut Window) {
        if let Some(focus) = &self.items.focus {
            window.focus(focus);
        }
    }

    pub(crate) fn clear_item_layers(&mut self) {
        self.items.selected.clear();
        self.items.menu = None;
        self.items.tagging = None;
        self.items.confirm = None;
    }

    pub(super) fn toggle_selected(&mut self, name: &str, cx: &mut Context<Self>) {
        if !self.items.selected.remove(name) {
            self.items.selected.insert(name.to_owned());
        }
        cx.notify();
    }

    fn save_tagging(&mut self, cx: &mut Context<Self>) {
        if let Some((name, _, tags)) = self.items.tagging.take() {
            library::set_tags(&name, tags);
            self.view.reload();
            cx.notify();
        }
    }

    fn step_preview(&mut self, offset: isize, cx: &mut Context<Self>) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        let items = &self.view.items;
        let Some(at) = items.iter().position(|item| item.name == preview.name) else {
            return;
        };
        if let Some(item) = at.checked_add_signed(offset).and_then(|at| items.get(at)) {
            preview.name = item.name.clone();
            cx.notify();
        }
    }

    pub fn item_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        // Ignore while typing in the search box.
        let on_items = self
            .items
            .focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window));
        if self.settings.is_some() {
            if key == "escape" {
                self.close_settings(window, cx);
            }
            return;
        }
        if self.view.tag_editor.is_some() {
            if key == "escape" {
                self.cancel_tag_edit(window);
                cx.notify();
            }
            return;
        }
        if self.view.app_picker.is_some() {
            if key == "escape" {
                self.close_app_picker(window, cx);
            }
            return;
        }
        match key {
            "escape" => {
                if self.items.confirm.take().is_some() {
                } else if self.items.tagging.is_some() {
                    self.save_tagging(cx);
                } else if self.items.menu.take().is_some() {
                } else if self.preview.take().is_some() {
                } else {
                    self.items.selected.clear();
                }
            }
            "enter" if self.items.confirm.is_some() => self.confirm_delete(window, cx),
            "left" if self.preview.is_some() && self.items.confirm.is_none() => {
                self.step_preview(-1, cx)
            }
            "right" if self.preview.is_some() && self.items.confirm.is_none() => {
                self.step_preview(1, cx)
            }
            "delete" | "backspace" if on_items && self.items.confirm.is_none() => {
                let current = self
                    .preview
                    .as_ref()
                    .and_then(|preview| self.view.items.iter().find(|i| i.name == preview.name));
                if let Some(item) = current.cloned() {
                    self.act(Action::Delete, vec![item], window, cx);
                }
            }
            "a" if on_items && event.keystroke.modifiers.secondary() && self.preview.is_none() => {
                self.items.selected = self.view.items.iter().map(|i| i.name.clone()).collect();
            }
            _ => return,
        }
        cx.notify();
    }

    pub fn item_overlays(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut layers = Vec::new();
        if self.settings.is_some() {
            return layers;
        }
        if self.preview.is_none() && !self.items.selected.is_empty() {
            layers.push(self.selection_bar(cx));
        }
        if let Some((item, position)) = self.items.menu.clone() {
            layers.push(self.context_menu(item, position, cx));
        }
        if let Some((_, position, chosen)) = self.items.tagging.clone() {
            layers.push(self.tag_popover(position, chosen, cx));
        }
        if let Some(items) = &self.items.confirm {
            let dialog = confirm_dialog(items, cx);
            layers.push(crate::ui::appear("confirm", 280, dialog).into_any_element());
        }
        if let Some((message, error)) = &self.items.toast {
            let toast = toast_view(message.clone(), *error);
            layers.push(crate::ui::appear("toast-in", 220, toast).into_any_element());
        }
        layers
    }

    fn context_menu(
        &self,
        item: Item,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let targets = self.targets(&item);
        let connected = self.view.drive_connected;
        let direct = library::direct_link_ready();
        let entry = |show: bool, glyph, color, label, action| {
            show.then_some(Some((glyph, color, label, action)))
        };
        let local_only = |i: &Item| i.path.is_some() && i.drive_id.is_none();
        let cloud_only = |i: &Item| i.path.is_none() && i.drive_id.is_some();
        let synced = |i: &Item| i.path.is_some() && i.drive_id.is_some();
        let any = |test: &dyn Fn(&Item) -> bool| targets.iter().any(test);
        let multi = targets.len() > 1;
        const PLAIN: u32 = 0xc8c8c8;
        const GREEN: u32 = 0x00bc7d;
        const AMBER: u32 = 0xfe9a00;
        const RED: u32 = 0xff6467;
        let delete = entry(true, "Trash", RED, "gallery.context.delete", Action::Delete);
        // `Some(None)` is a separator, `None` is hidden.
        let favorite = targets.iter().all(Item::is_favorite);
        let star = entry(
            true,
            if favorite { "StarFilled" } else { "Star" },
            PLAIN,
            "",
            Action::Favorite,
        );
        let raw: Vec<Option<Option<(&str, u32, &str, Action)>>> = if multi {
            vec![
                star,
                entry(
                    connected && any(&local_only),
                    "Upload",
                    PLAIN,
                    "gallery.context.uploadToDrive",
                    Action::Upload,
                ),
                entry(
                    any(&cloud_only),
                    "Check",
                    GREEN,
                    "gallery.context.downloadLocal",
                    Action::Download,
                ),
                entry(
                    any(&synced),
                    "Cloud",
                    AMBER,
                    "gallery.context.removeLocalCloud",
                    Action::RemoveLocal,
                ),
                Some(None),
                entry(
                    any(&|i| i.drive_id.is_some()),
                    "Link",
                    PLAIN,
                    "gallery.context.copyDriveLinks",
                    Action::DriveLink,
                ),
                entry(
                    direct,
                    "Link",
                    PLAIN,
                    "gallery.context.copyDirectLinks",
                    Action::DirectLink,
                ),
                Some(None),
                delete,
            ]
        } else {
            vec![
                star,
                entry(
                    true,
                    "ExternalLink",
                    PLAIN,
                    "gallery.context.open",
                    Action::Open,
                ),
                entry(true, "Pencil", PLAIN, "gallery.context.edit", Action::Edit),
                entry(
                    true,
                    "Folder",
                    PLAIN,
                    "gallery.context.showInFolder",
                    Action::Reveal,
                ),
                entry(
                    !self.view.tags.is_empty(),
                    "Tag",
                    PLAIN,
                    "gallery.tags.assignTags",
                    Action::Tags,
                ),
                Some(None),
                entry(
                    true,
                    "Copy",
                    PLAIN,
                    "gallery.context.copyImage",
                    Action::Copy,
                ),
                entry(
                    connected && local_only(&item),
                    "Upload",
                    PLAIN,
                    "gallery.context.uploadToDrive",
                    Action::Upload,
                ),
                entry(
                    item.drive_id.is_some(),
                    "Link",
                    PLAIN,
                    "gallery.context.copyDriveLink",
                    Action::DriveLink,
                ),
                entry(
                    direct,
                    "Link",
                    PLAIN,
                    "gallery.context.copyDirectLink",
                    Action::DirectLink,
                ),
                Some(None),
                entry(
                    cloud_only(&item),
                    "Check",
                    GREEN,
                    "gallery.context.downloadLocal",
                    Action::Download,
                ),
                entry(
                    synced(&item),
                    "Cloud",
                    AMBER,
                    "gallery.context.removeLocalCloud",
                    Action::RemoveLocal,
                ),
                delete,
            ]
        };
        let separator = || div().my_1().h_px().bg(rgba(0xffffff14));
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut gap = false;
        if multi {
            rows.push(
                div()
                    .px_3()
                    .py(px(9.))
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgba(0x66666680))
                    .child(tf(
                        "gallery.context.selectedN",
                        &[&self.items.selected.len()],
                    ))
                    .into_any_element(),
            );
            gap = true;
        }
        for (index, row) in raw.into_iter().flatten().enumerate() {
            let Some((glyph, color, label, action)) = row else {
                gap = !rows.is_empty();
                continue;
            };
            if std::mem::take(&mut gap) {
                rows.push(separator().into_any_element());
            }
            let danger = action == Action::Delete;
            let targets = targets.clone();
            let item = item.clone();
            rows.push(
                div()
                    .id(("menu", index))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px_3()
                    .py(px(7.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .line_height(px(13.))
                    .text_color(rgb(if danger { RED } else { PLAIN }))
                    .hover(move |style| {
                        style.bg(if danger {
                            rgba(0xef44441a)
                        } else {
                            rgba(0xffffff14)
                        })
                    })
                    .child(div().opacity(0.5).child(icon(glyph, color, 13.)))
                    .child(if action == Action::Favorite {
                        favorite_label(favorite)
                    } else {
                        t(label)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if action == Action::Tags {
                            this.items.menu = None;
                            this.items.tagging =
                                Some((item.name.clone(), position, item.tags.clone()));
                            cx.notify();
                        } else {
                            this.act(action, targets.clone(), window, cx);
                        }
                    }))
                    .into_any_element(),
            );
        }
        popup(
            position,
            div()
                .min_w(px(200.))
                .py_1()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.items.menu = None;
                    cx.notify();
                }))
                .children(rows),
        )
    }

    fn tag_popover(
        &self,
        position: Point<Pixels>,
        chosen: Vec<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = self.view.tags.iter().enumerate().map(|(index, tag)| {
            let id = tag.id.clone();
            let checked = chosen.contains(&id);
            let color = tag_color(&tag.color);
            div()
                .id(("assign-tag", index))
                .flex()
                .items_center()
                .gap(px(10.))
                .px_3()
                .py(px(6.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(rgb(0xc8c8c8))
                .hover(|style| style.bg(rgba(0xffffff14)))
                .child(
                    div()
                        .size(px(12.))
                        .flex_shrink_0()
                        .rounded_full()
                        .border_2()
                        .border_color(color)
                        .when(checked, |dot| dot.bg(color)),
                )
                .child(div().flex_1().child(tag.name.clone()))
                .when(checked, |row| {
                    row.child(icon("Check", accent().bright, 12.))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some((_, _, tags)) = &mut this.items.tagging {
                        match tags.iter().position(|tag| tag == &id) {
                            Some(at) => {
                                tags.remove(at);
                            }
                            None => tags.push(id.clone()),
                        }
                        cx.notify();
                    }
                }))
        });
        popup(
            position,
            div()
                .min_w(px(200.))
                .py_2()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.save_tagging(cx)))
                .child(
                    div()
                        .px_3()
                        .pb(px(6.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0x666666))
                        .child(text::upper(&t("gallery.tags.title"))),
                )
                .children(rows),
        )
    }

    fn selection_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let items = self.selected_items();
        let any = |test: &dyn Fn(&Item) -> bool| items.iter().any(test);
        let button = |show: bool, id, glyph, label, kind, action: Action| {
            show.then(|| {
                action_button(id, glyph, t(label), kind).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let items = this.selected_items();
                        this.act(action, items, window, cx);
                    },
                ))
            })
        };
        let buttons = [
            button(
                self.view.drive_connected && any(&|i| i.path.is_some() && i.drive_id.is_none()),
                "selection-upload",
                "Upload",
                "gallery.selection.uploadToDrive",
                Kind::Default,
                Action::Upload,
            ),
            button(
                any(&|i| i.path.is_none()),
                "selection-download",
                "Check",
                "gallery.selection.download",
                Kind::Primary,
                Action::Download,
            ),
            button(
                any(&|i| i.path.is_some() && i.drive_id.is_some()),
                "selection-remove-local",
                "Cloud",
                "gallery.selection.removeLocal",
                Kind::Default,
                Action::RemoveLocal,
            ),
            button(
                any(&|i| i.drive_id.is_some()),
                "selection-drive-link",
                "Link",
                "gallery.selection.driveLink",
                Kind::Default,
                Action::DriveLink,
            ),
            button(
                library::direct_link_ready(),
                "selection-direct-link",
                "Link",
                "gallery.selection.directLink",
                Kind::Default,
                Action::DirectLink,
            ),
            button(
                true,
                "selection-delete",
                "Trash",
                "gallery.selection.delete",
                Kind::Danger,
                Action::Delete,
            ),
        ];
        let count = self.items.selected.len();
        div()
            .absolute()
            .bottom(px(16.))
            .left(px(super::SIDEBAR))
            .right_0()
            .flex()
            .justify_center()
            .child(
                super::glass::floating()
                    .pl_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .pr_2()
                            .border_r_1()
                            .border_color(rgba(0xffffff1f))
                            .child(
                                div()
                                    .id("clear-selection")
                                    .tooltip(tooltip(t("gallery.selection.clearTitle")))
                                    .size(px(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(0x222222)))
                                    .child(icon("X", 0x999999, 12.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.items.selected.clear();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tf("gallery.selection.selected", &[&count])),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .children(buttons.into_iter().flatten()),
                    ),
            )
            .into_any_element()
    }

    pub fn render_preview(&mut self, cx: &mut Context<Self>) -> Div {
        let all = self.view.items.clone();
        let name = self
            .preview
            .as_ref()
            .map(|preview| preview.name.clone())
            .unwrap_or_default();
        let Some(index) = all.iter().position(|item| item.name == name) else {
            self.preview = None;
            cx.notify();
            return div().size_full().bg(super::glass::backdrop());
        };
        let item = all[index].clone();

        // A click outside the picture closes the preview.
        let source = item.path.clone().or_else(|| {
            item.drive_id
                .as_deref()
                .and_then(|id| library::cached_thumbnail(id, 1600))
        });
        let dimensions = source.and_then(|path| image::image_dimensions(path).ok());
        let area = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
        let picture_area = area.clone();

        let picture = match (&item.path, &item.drive_id) {
            // GPUI cannot decode AVIF.
            (Some(path), _) => if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("avif"))
            {
                img(crate::thumbnail::full_source(path.clone()))
            } else {
                img(path.clone())
            }
            .with_loading(preview_loading)
            .with_fallback(preview_error),
            (None, Some(id)) => img(crate::thumbnail::drive_source(id.clone(), 1600))
                .with_loading(preview_loading)
                .with_fallback(preview_error),
            (None, None) => img(std::path::PathBuf::new()),
        };

        let badge = |text: String| {
            div()
                .px(px(8.))
                .rounded_full()
                .bg(rgba(0xffffff1a))
                .text_color(rgb(0xc8c8d0))
                .child(text)
        };
        let extension = std::path::Path::new(&item.name)
            .extension()
            .map(|extension| extension.to_string_lossy().to_uppercase());
        let details = div()
            .flex()
            .items_center()
            .gap_2()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_xs()
            .text_color(rgba(0xffffff80))
            .when_some(item.date, |row, date| {
                row.child(text::date_time(date.naive_local()))
            })
            .when(item.size > 0, |row| {
                row.child("·").child(text::format_size(item.size))
            })
            .when_some(extension, |row, extension| {
                row.child(
                    badge(extension)
                        .text_size(px(10.))
                        .font_weight(FontWeight::BOLD),
                )
            })
            .when_some(item.app.clone(), |row, app| row.child(badge(app)))
            .children(self.tag_chips(&item.tags, 10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(one_line(div()).child(item.name.clone())),
            );

        let round = |id: &'static str, glyph: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .occlude()
                .size(px(44.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(rgba(super::glass::EDGE))
                .bg(rgba(super::glass::SHEET))
                .shadow_lg()
                .cursor_pointer()
                .hover(|style| style.bg(rgb(0x30303c)))
                .child(icon(glyph, 0xececee, 18.))
        };
        let button = |show: bool, id, glyph, label, kind, action: Action| {
            let item = item.clone();
            show.then(|| {
                action_button(id, glyph, t(label), kind).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.act(action, vec![item.clone()], window, cx);
                    },
                ))
            })
        };
        let local = item.path.is_some();
        let remote = item.drive_id.is_some();
        let buttons = [
            button(
                true,
                "preview-open",
                "ExternalLink",
                "gallery.preview.open",
                Kind::Default,
                Action::Open,
            ),
            button(
                true,
                "preview-reveal",
                "Folder",
                "gallery.preview.showInFolder",
                Kind::Default,
                Action::Reveal,
            ),
            button(
                true,
                "preview-copy",
                "Copy",
                "gallery.preview.copy",
                Kind::Default,
                Action::Copy,
            ),
            button(
                item.drive_link.is_some(),
                "preview-in-drive",
                "Cloud",
                "gallery.preview.openInDrive",
                Kind::Default,
                Action::OpenInDrive,
            ),
            button(
                library::direct_link_ready(),
                "preview-direct-link",
                "Link",
                "gallery.preview.directLink",
                Kind::Primary,
                Action::DirectLink,
            ),
            button(
                remote,
                "preview-drive-link",
                "Link",
                "gallery.preview.driveLinkCopy",
                Kind::Default,
                Action::DriveLink,
            ),
            button(
                self.view.drive_connected && local && !remote,
                "preview-upload",
                "Upload",
                "gallery.preview.uploadToDrive",
                Kind::Primary,
                Action::Upload,
            ),
            button(
                remote && !local,
                "preview-download",
                "Check",
                "gallery.preview.downloadLocal",
                Kind::Primary,
                Action::Download,
            ),
            button(
                remote && local,
                "preview-remove-local",
                "Cloud",
                "gallery.preview.removeLocal",
                Kind::Default,
                Action::RemoveLocal,
            ),
            button(
                true,
                "preview-delete",
                "Trash",
                "gallery.preview.delete",
                Kind::Danger,
                Action::Delete,
            ),
        ];
        let menu_item = item.clone();
        let header = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .p(px(10.))
            .child(
                super::glass::floating()
                    .debug_selector(|| "preview-info".to_owned())
                    .flex_1()
                    .min_w_0()
                    .h(px(56.))
                    .px(px(18.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(0xf5f5f7))
                                    .child(one_line(div()).child(item.title.clone().map_or_else(
                                        || t("common.screenshot"),
                                        SharedString::from,
                                    ))),
                            )
                            .child(details),
                    ),
            )
            .child(
                super::glass::floating()
                    .flex_shrink_0()
                    .h(px(56.))
                    .pl(px(18.))
                    .gap(px(14.))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgba(0xffffff80))
                            .child(format!("{} / {}", index + 1, all.len())),
                    )
                    .child({
                        let favorite = item.is_favorite();
                        let item = item.clone();
                        div()
                            .id("preview-favorite")
                            .size(px(42.))
                            .mr(px(-10.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgba(0xffffff1a)))
                            .tooltip(tooltip(favorite_label(favorite)))
                            .child(if favorite {
                                icon("StarFilled", crate::ui::accent().bright, 16.)
                            } else {
                                icon("Star", 0xececee, 16.)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(Action::Favorite, vec![item.clone()], window, cx)
                            }))
                    })
                    .child(
                        div()
                            .id("close-preview")
                            .debug_selector(|| "close-preview".to_owned())
                            .size(px(42.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgba(0xffffff1a)))
                            .child(icon("X", 0xececee, 16.))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preview = None;
                                cx.notify();
                            })),
                    ),
            );
        let shown = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .overflow_hidden()
            .child(
                // A percentage height would grow to the image's own.
                div()
                    .absolute()
                    .top_1()
                    .bottom_1()
                    .left(px(66.))
                    .right(px(66.))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.open_menu(menu_item.clone(), event.position, window, cx)
                        }),
                    )
                    .child(picture.size_full().object_fit(ObjectFit::Contain))
                    .child(
                        canvas(
                            move |bounds, _, _| picture_area.set(bounds),
                            |_, _, _, _| (),
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    ),
            )
            .when(index > 0, |el| {
                el.child(
                    div().absolute().left(px(12.)).child(
                        round("previous-image", "ChevronLeft")
                            .on_click(cx.listener(|this, _, _, cx| this.step_preview(-1, cx))),
                    ),
                )
            })
            .when(index + 1 < all.len(), |el| {
                el.child(
                    div().absolute().right(px(12.)).child(
                        round("next-image", "ChevronRight")
                            .on_click(cx.listener(|this, _, _, cx| this.step_preview(1, cx))),
                    ),
                )
            });
        let actions = div()
            .flex_shrink_0()
            .flex()
            .justify_center()
            .p(px(10.))
            .child(
                super::glass::floating()
                    .debug_selector(|| "preview-actions".to_owned())
                    .max_w_full()
                    .flex_wrap()
                    .justify_center()
                    .rounded(px(26.))
                    .children(buttons.into_iter().flatten()),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family("Manrope")
            .line_height(relative(1.5))
            .bg(super::glass::backdrop())
            .text_color(rgb(0xe3e3e3))
            .when(cfg!(any(windows, target_os = "macos")), |el| {
                el.child(titlebar("Shotcove".into(), true, true))
            })
            .when(!cfg!(any(windows, target_os = "macos")), |el| el.pt_3())
            .child(
                div()
                    .id("preview")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .px(px(2.))
                    .pb(px(2.))
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        let bounds = area.get();
                        let painted = match dimensions {
                            Some((w, h)) if w > 0 && h > 0 => {
                                ObjectFit::Contain.get_bounds(bounds, size(w.into(), h.into()))
                            }
                            _ => bounds,
                        };
                        if !painted.contains(&event.position()) {
                            this.preview = None;
                            cx.notify();
                        }
                    }))
                    .child(header)
                    .child(shown)
                    .child(actions),
            )
    }

    pub(super) fn show_preview(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_items(window);
        self.notice = None;
        self.preview = Some(Preview { name });
        cx.notify();
    }

    pub(super) fn tag_chips(&self, ids: &[String], text: f32) -> Vec<Div> {
        ids.iter()
            .filter_map(|id| self.view.tags.iter().find(|tag| &tag.id == id))
            .map(|tag| tag_chip(&tag.name, &tag.color, text))
            .collect()
    }
}

pub(super) fn tag_color(color: &str) -> Rgba {
    let value = u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0x666666);
    rgb(value)
}

pub(super) fn tag_chip(name: &str, color: &str, text: f32) -> Div {
    let mut background = tag_color(color);
    background.a = 0.8;
    div()
        .px(px(6.))
        .rounded_full()
        .bg(background)
        .text_size(px(text))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgba(0xffffffe6))
        .child(name.to_owned())
}

fn centered_note() -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .text_sm()
        .text_color(rgb(0x666666))
}

fn preview_loading() -> AnyElement {
    centered_note()
        .child(spinner("preview-loading", 16.))
        .child(t("common.loading"))
        .into_any_element()
}

fn preview_error() -> AnyElement {
    centered_note()
        .child(t("gallery.previewLoadError"))
        .into_any_element()
}

/// Stays inside the window.
fn popup(position: Point<Pixels>, content: Div) -> AnyElement {
    deferred(
        anchored().position(position + point(px(2.), px(2.))).child(
            content
                .occlude()
                .rounded(px(16.))
                .border_1()
                .border_color(rgba(super::glass::EDGE))
                .bg(rgba(super::glass::SHEET))
                .shadow_lg()
                .font_family("Manrope")
                .line_height(relative(1.5))
                .with_animation("popup", crate::ui::entrance(180), |popup, t| {
                    popup.opacity(t)
                }),
        ),
    )
    .with_priority(1)
    .into_any_element()
}

#[derive(Clone, Copy)]
enum Kind {
    Default,
    Primary,
    Danger,
}

fn action_button(
    id: &'static str,
    glyph: &'static str,
    label: SharedString,
    kind: Kind,
) -> Stateful<Div> {
    let (background, hover, color): (Rgba, Rgba, u32) = match kind {
        Kind::Default => (rgba(0xffffff12), rgba(0xffffff24), 0xececee),
        Kind::Primary => (rgb(accent().bright), rgb(accent().soft), 0x0f0f0f),
        Kind::Danger => (rgba(0xfb2c3633), rgba(0xfb2c364d), 0xff6467),
    };
    let button = div()
        .id(id)
        .occlude()
        .flex()
        .items_center()
        .gap(px(6.))
        .px_3()
        .py_2()
        .rounded_full()
        .cursor_pointer()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .bg(background)
        .text_color(rgb(color))
        .hover(move |style| style.bg(hover));
    // An empty glyph means text only.
    button
        .when(!glyph.is_empty(), |button| {
            button.child(icon(glyph, color, 14.))
        })
        .child(label)
}

fn display_name(item: &Item) -> String {
    let name = item.title.as_ref().unwrap_or(&item.name);
    match name.char_indices().nth(60) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.clone(),
    }
}

fn confirm_dialog(items: &[Item], cx: &mut Context<Gallery>) -> AnyElement {
    let local = items.iter().any(|item| item.path.is_some());
    let remote = items.iter().any(|item| item.drive_id.is_some());
    let from = t(match (local, remote) {
        (true, true) => "gallery.confirm.fromBoth",
        (_, true) => "gallery.confirm.fromDrive",
        _ => "gallery.confirm.fromLocal",
    });
    let message = match items {
        [item] => tf("gallery.confirm.single", &[&display_name(item), &from]),
        _ => tf("gallery.confirm.multi", &[&items.len(), &from]),
    };
    div()
        .id("confirm-backdrop")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x000000b3))
        .on_click(cx.listener(|this, _, _, cx| {
            this.items.confirm = None;
            cx.notify();
        }))
        .child(
            div()
                .id("confirm")
                .occlude()
                .w(px(384.))
                .p_6()
                .rounded(px(16.))
                .border_1()
                .border_color(rgba(super::glass::EDGE))
                .bg(rgba(super::glass::SHEET))
                .shadow_lg()
                .child(
                    div()
                        .mb_2()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xf5f5f5))
                        .child(t("gallery.confirm.title")),
                )
                .child(div().text_sm().text_color(rgb(0x999999)).child(message))
                .child(
                    div()
                        .mt_5()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            action_button(
                                "confirm-cancel",
                                "",
                                t("gallery.confirm.cancel"),
                                Kind::Default,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.items.confirm = None;
                                cx.notify();
                            })),
                        )
                        .child(
                            action_button(
                                "confirm-delete",
                                "",
                                t("gallery.confirm.delete"),
                                Kind::Danger,
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| this.confirm_delete(window, cx)),
                            ),
                        ),
                ),
        )
        .into_any_element()
}

fn toast_icon(error: bool) -> Div {
    let color = if error { 0xff6467 } else { 0x00d492 };
    let mark = |top: f32, height: f32| {
        div()
            .absolute()
            .left(px(7.25))
            .top(px(top))
            .w(px(1.5))
            .h(px(height))
            .rounded_full()
            .bg(rgb(color))
    };
    let circle = div()
        .relative()
        .flex_shrink_0()
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(rgb(color));
    if error {
        circle.child(mark(3., 5.5)).child(mark(10., 1.5))
    } else {
        circle.child(
            div()
                .absolute()
                .top(px(2.5))
                .left(px(2.5))
                .child(icon("Check", color, 9.)),
        )
    }
}

fn toast_view(message: SharedString, error: bool) -> AnyElement {
    let short: SharedString = match message.char_indices().nth(44) {
        Some((end, _)) => format!("{}…", &message[..end]).into(),
        None => message.clone(),
    };
    div()
        .absolute()
        .bottom(px(96.))
        .w_full()
        .flex()
        .justify_center()
        .child(
            div()
                .id("toast")
                .max_w(px(384.))
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_3()
                .rounded(px(16.))
                .border_1()
                .shadow_lg()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .map(|toast| {
                    if error {
                        toast
                            .bg(rgba(0x460809e6))
                            .border_color(rgba(0xfb2c364d))
                            .text_color(rgb(0xffe2e2))
                    } else {
                        toast
                            .bg(rgba(0x222222f2))
                            .border_color(rgba(0xffffff1a))
                            .text_color(rgb(0xf5f5f5))
                    }
                })
                .tooltip(tooltip(message))
                .child(toast_icon(error))
                .child(div().min_w_0().whitespace_nowrap().child(short)),
        )
        .into_any_element()
}
