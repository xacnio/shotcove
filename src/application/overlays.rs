//! Layers over the gallery: setup wizard and dialogs.

use super::{
    change_settings,
    dialogs::{legal_version, screen_permission, LegalUpdate, UpdateModal, WhatsNew},
    onboarding::Onboarding,
    updates,
};
use crate::{config, current_config, ui::px};
use gpui::{prelude::*, *};

/// What a newly opened gallery shows first.
#[derive(Debug, PartialEq)]
enum Intro {
    Onboarding,
    Legal,
    News,
}

fn intro(settings: &config::Settings, legal: &str) -> Intro {
    if !settings.onboarded {
        Intro::Onboarding
    } else if settings.accepted_legal_version != legal {
        Intro::Legal
    } else {
        Intro::News
    }
}

#[derive(Default)]
pub struct Overlays {
    onboarding: Option<(Entity<Onboarding>, Subscription)>,
    legal: Option<(Entity<LegalUpdate>, Subscription)>,
    whats_new: Option<(Entity<WhatsNew>, Subscription)>,
    update: Option<(Entity<UpdateModal>, Subscription)>,
    permission_denied: bool,
    checking_permission: bool,
}

fn save(cx: &mut App, change: impl FnOnce(&mut config::Settings)) {
    if let Err(error) = change_settings(cx, change) {
        log::warn!("{error}");
    }
}

impl Overlays {
    pub fn visible(&self) -> bool {
        self.onboarding.is_some()
            || self.legal.is_some()
            || self.whats_new.is_some()
            || self.update.is_some()
            || self.permission_denied
    }

    pub fn opened(&mut self, cx: &mut Context<Self>) {
        self.check_permission(cx);
        match intro(&current_config(), &legal_version()) {
            Intro::Onboarding => self.onboard(cx),
            Intro::Legal => {
                if self.legal.is_none() {
                    let view = cx.new(|_| LegalUpdate::default());
                    let closed = cx.subscribe(&view, |this, _, _: &DismissEvent, cx| {
                        this.legal = None;
                        // Saved before the dialog closes.
                        this.news(cx);
                        cx.refresh_windows();
                    });
                    self.legal = Some((view, closed));
                }
            }
            Intro::News => self.news(cx),
        }
        cx.notify();
    }

    pub fn onboard(&mut self, cx: &mut Context<Self>) {
        if self.onboarding.is_some() {
            return;
        }
        let view = cx.new(Onboarding::new);
        let closed = cx.subscribe(&view, |this, _, _: &DismissEvent, cx| {
            this.onboarding = None;
            cx.refresh_windows();
        });
        self.onboarding = Some((view, closed));
        cx.notify();
    }

    /// Unseen releases, then a pending update.
    fn news(&mut self, cx: &mut Context<Self>) {
        if self.whats_new.is_some() {
            return;
        }
        let last = current_config().last_seen_version;
        if last.is_empty() || updates::compare_versions(updates::VERSION, &last).is_le() {
            if last != updates::VERSION {
                save(cx, |settings| {
                    settings.last_seen_version = updates::VERSION.into()
                });
            }
            self.offer_update(cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let releases = cx
                .background_executor()
                .spawn(async { updates::history() })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                let releases = updates::unseen(releases, &last);
                if releases.is_empty() {
                    save(cx, |settings| {
                        settings.last_seen_version = updates::VERSION.into()
                    });
                    this.offer_update(cx);
                } else {
                    let view = cx.new(|_| WhatsNew::new(releases));
                    let closed = cx.subscribe(&view, |this, _, _: &DismissEvent, cx| {
                        this.whats_new = None;
                        save(cx, |settings| {
                            settings.last_seen_version = updates::VERSION.into()
                        });
                        this.offer_update(cx);
                        cx.refresh_windows();
                    });
                    this.whats_new = Some((view, closed));
                }
                cx.refresh_windows();
            });
        })
        .detach();
    }

    /// The startup check finished.
    pub fn update_found(&mut self, cx: &mut Context<Self>) {
        if self.onboarding.is_none() && self.legal.is_none() && self.whats_new.is_none() {
            self.offer_update(cx);
        }
    }

    /// Once per version.
    fn offer_update(&mut self, cx: &mut Context<Self>) {
        let Some(update) = updates::pending() else {
            return;
        };
        if self.update.is_some() || current_config().last_notified_update_version == update.version
        {
            return;
        }
        let view = cx.new(|_| UpdateModal::new(update));
        let closed = cx.subscribe(&view, |this, view, _: &DismissEvent, cx| {
            let version = view.read(cx).update.version.clone();
            this.update = None;
            save(cx, |settings| {
                settings.last_notified_update_version = version
            });
            cx.refresh_windows();
        });
        self.update = Some((view, closed));
        cx.notify();
    }

    #[cfg(target_os = "macos")]
    fn check_permission(&mut self, cx: &mut Context<Self>) {
        self.checking_permission = true;
        cx.spawn(async move |this, cx| {
            let granted = cx
                .background_executor()
                .spawn(async { crate::capture_macos::probe_permission() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.checking_permission = false;
                this.permission_denied = !granted;
                cx.refresh_windows();
            });
        })
        .detach();
    }

    #[cfg(not(target_os = "macos"))]
    fn check_permission(&mut self, _: &mut Context<Self>) {
        self.permission_denied = false;
        self.checking_permission = false;
    }
}

impl Render for Overlays {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keeps the title bar usable.
        let top = if cfg!(any(windows, target_os = "macos")) {
            48.
        } else {
            0.
        };
        let permission = self.permission_denied.then(|| {
            screen_permission(
                self.checking_permission,
                div()
                    .id("permission-retry")
                    .on_click(cx.listener(|this, _, _, cx| this.check_permission(cx))),
                div().id("permission-open").on_click(|_, _, cx| {
                    cx.open_url(
                        "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
                    )
                }),
            )
        });
        div()
            .absolute()
            .top(px(top))
            .left_0()
            .right_0()
            .bottom_0()
            // Keeps typing from reaching gallery key actions.
            .on_key_down(|_, _, cx| cx.stop_propagation())
            .children(self.onboarding.as_ref().map(|(view, _)| view.clone()))
            .children(self.legal.as_ref().map(|(view, _)| view.clone()))
            .children(self.whats_new.as_ref().map(|(view, _)| view.clone()))
            .children(self.update.as_ref().map(|(view, _)| view.clone()))
            .children(permission)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` also exports a `test` macro.
    use core::prelude::v1::test;

    #[test]
    fn a_new_user_sees_the_wizard_and_changed_terms_are_asked_again() {
        let mut settings = config::Settings::default();
        assert_eq!(intro(&settings, "v2"), Intro::Onboarding);
        settings.onboarded = true;
        settings.accepted_legal_version = "v1".into();
        assert_eq!(intro(&settings, "v2"), Intro::Legal);
        settings.accepted_legal_version = "v2".into();
        assert_eq!(intro(&settings, "v2"), Intro::News);
    }
}
