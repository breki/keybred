//! Keyboard-accessible release checks and restart confirmation.

use gpui::{
    Context, Div, InteractiveElement, KeyDownEvent, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, point, px,
    rgb,
};

use super::{TerminalWindow, dialogs::Kind, settings, ui_colors};
use crate::updater::{self, Offer, StagedUpdate};

#[derive(Default)]
pub(super) struct Updates {
    generation: u64,
    dialog: Option<UpdateDialog>,
    selected: usize,
    checking: bool,
    notes_scroll: ScrollHandle,
}

impl Updates {
    pub(super) fn for_profile(
        app_id: Option<&str>,
        benchmark: bool,
    ) -> Option<Self> {
        (!benchmark && app_id == Some("keybred") && updater::supported())
            .then(Self::default)
    }
}

enum UpdateDialog {
    Checking,
    Offer(Offer, bool),
    Downloading,
    Ready(StagedUpdate),
    Message(String),
}

#[derive(Clone, Copy)]
enum Choice {
    Dismiss,
    Download,
    OpenPage,
    Restart,
}

impl UpdateDialog {
    fn buttons(&self) -> &[(&'static str, Choice)] {
        match self {
            Self::Checking | Self::Downloading => {
                &[("Cancel", Choice::Dismiss)]
            }
            Self::Offer(_, true) => &[
                ("Later", Choice::Dismiss),
                ("Update", Choice::Download),
                ("View on GitHub", Choice::OpenPage),
            ],
            Self::Offer(_, false) => &[
                ("Later", Choice::Dismiss),
                ("View on GitHub", Choice::OpenPage),
            ],
            Self::Ready(_) => &[
                ("Later", Choice::Dismiss),
                ("Restart to update", Choice::Restart),
            ],
            Self::Message(_) => &[("Close", Choice::Dismiss)],
        }
    }
}

impl TerminalWindow {
    pub(super) fn select_update_edge(&mut self, last: bool) {
        if let Some(updates) = &mut self.updates
            && let Some(dialog) = &updates.dialog
        {
            updates.selected =
                if last { dialog.buttons().len() - 1 } else { 0 };
        }
    }

    pub(super) fn update_tab_edge(&self, backwards: bool) -> bool {
        self.updates.as_ref().is_none_or(|updates| {
            updates.dialog.as_ref().is_none_or(|dialog| {
                updates.selected
                    == if backwards {
                        0
                    } else {
                        dialog.buttons().len() - 1
                    }
            })
        })
    }

    pub(super) fn check_updates_at_launch(&mut self, cx: &mut Context<Self>) {
        let Some(updates) = self.updates.as_mut() else {
            return;
        };
        let stamp = self
            .preferences_path
            .as_ref()
            .map(|path| path.with_file_name("last-release-check"));
        let executor = cx.background_executor().clone();
        let job = executor.spawn(async move {
            (
                updater::last_failure(),
                stamp.is_some_and(|stamp| {
                    updater::automatic_check_due(
                        &stamp,
                        std::time::SystemTime::now(),
                    )
                }),
            )
        });
        updates.generation += 1;
        let generation = updates.generation;
        cx.spawn(async move |entity, cx| {
            let (failure, automatic) = job.await;
            let _ = entity.update(cx, |view, cx| {
                let Some(updates) = view
                    .updates
                    .as_mut()
                    .filter(|updates| updates.generation == generation)
                else {
                    return;
                };
                if let Some(message) = failure {
                    updates.dialog = Some(UpdateDialog::Message(format!(
                        "Update could not be installed. {message}"
                    )));
                    cx.notify();
                } else if automatic {
                    view.check_updates(false, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn has_update_dialog(&self) -> bool {
        self.updates
            .as_ref()
            .is_some_and(|updates| updates.dialog.is_some())
    }

    pub(super) fn check_updates(
        &mut self,
        manual: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(updates) = self.updates.as_mut() else {
            return;
        };
        if updates.checking {
            if manual {
                updates.dialog = Some(UpdateDialog::Checking);
                cx.notify();
            }
            return;
        }
        updates.checking = true;
        updates.generation += 1;
        let generation = updates.generation;
        updates.selected = 0;
        updates.notes_scroll.set_offset(point(px(0.), px(0.)));
        if manual {
            updates.dialog = Some(UpdateDialog::Checking);
            cx.notify();
        }
        let job = cx.background_executor().spawn(async move {
            (updater::check(), updater::installation_can_update())
        });
        cx.spawn(async move |entity, cx| {
            let (result, can_update) = job.await;
            let _ = entity.update(cx, |view, cx| {
                let Some(updates) = view
                    .updates
                    .as_mut()
                    .filter(|updates| updates.generation == generation)
                else {
                    return;
                };
                updates.checking = false;
                let show_outcome =
                    matches!(updates.dialog, Some(UpdateDialog::Checking));
                updates.dialog = match result {
                    Ok(Some(offer)) => {
                        let install = can_update && offer.asset.is_some();
                        Some(UpdateDialog::Offer(offer, install))
                    }
                    Ok(None) if show_outcome => Some(UpdateDialog::Message(
                        "Keybred is up to date.".into(),
                    )),
                    Err(error) if show_outcome => Some(UpdateDialog::Message(
                        format!("Could not check for updates. {error}"),
                    )),
                    _ => None,
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn update_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(updates) = self.updates.as_mut() else {
            return;
        };
        let Some(dialog) = updates.dialog.as_ref() else {
            return;
        };
        let modifiers = event.keystroke.modifiers;
        if modifiers.control
            || modifiers.alt
            || modifiers.platform
            || modifiers.function
        {
            return;
        }
        let count = dialog.buttons().len();
        match event.keystroke.key.as_str() {
            "right" | "tab" if !modifiers.shift => {
                updates.selected = (updates.selected + 1) % count;
            }
            "left" | "tab" => {
                updates.selected = (updates.selected + count - 1) % count;
            }
            "up" | "down" | "pageup" | "pagedown" | "home" | "end" => {
                let scroll = &updates.notes_scroll;
                let offset = scroll.offset().y;
                let page = scroll.bounds().size.height;
                let most = -scroll.max_offset().y;
                let next = match event.keystroke.key.as_str() {
                    "up" => offset + px(36.),
                    "down" => offset - px(36.),
                    "pageup" => offset + page,
                    "pagedown" => offset - page,
                    "home" => px(0.),
                    _ => most,
                };
                scroll.set_offset(point(px(0.), next.clamp(most, px(0.))));
            }
            "escape" if !event.is_held => {
                self.choose_update(Choice::Dismiss, window, cx);
            }
            "enter" if !event.is_held => {
                let choice = dialog.buttons()[updates.selected].1;
                self.choose_update(choice, window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn choose_update(
        &mut self,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(updates) = self.updates.as_mut() else {
            return;
        };
        match choice {
            Choice::Dismiss => {
                updates.generation += 1;
                updates.checking = false;
                updates.dialog = None;
            }
            Choice::OpenPage => {
                if let Some(UpdateDialog::Offer(offer, _)) = &updates.dialog {
                    cx.open_url(&offer.page());
                }
            }
            Choice::Download => {
                let Some(UpdateDialog::Offer(offer, true)) =
                    updates.dialog.take()
                else {
                    return;
                };
                updates.selected = 0;
                updates.dialog = Some(UpdateDialog::Downloading);
                let generation = updates.generation;
                let job = cx
                    .background_executor()
                    .spawn(async move { offer.download() });
                cx.spawn(async move |entity, cx| {
                    let result = job.await;
                    let _ = entity.update(cx, |view, cx| {
                        let Some(updates) = view
                            .updates
                            .as_mut()
                            .filter(|updates| updates.generation == generation)
                        else {
                            return;
                        };
                        updates.dialog = Some(match result {
                            Ok(staged) => UpdateDialog::Ready(staged),
                            Err(error) => UpdateDialog::Message(format!(
                                "Could not download the update. {error}"
                            )),
                        });
                        cx.notify();
                    });
                })
                .detach();
            }
            Choice::Restart => {
                if let Err(error) = self.save_workspace(Some(window), cx) {
                    if let Some(updates) = &mut self.updates {
                        updates.selected = 0;
                        updates.dialog = Some(UpdateDialog::Message(format!(
                            "Could not save open tabs. {error}"
                        )));
                    }
                    cx.notify();
                    return;
                }
                self.save_placement(window);
                let Some(updates) = &mut self.updates else {
                    return;
                };
                if let Some(UpdateDialog::Ready(staged)) = updates.dialog.take()
                {
                    match staged.start() {
                        Ok(()) => window.remove_window(),
                        Err(error) => {
                            updates.selected = 0;
                            updates.dialog = Some(UpdateDialog::Message(
                                format!("Could not start the updater. {error}"),
                            ));
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    pub(super) fn render_update_dialog(
        &self,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let updates = self.updates.as_ref()?;
        let dialog = updates.dialog.as_ref()?;
        let colors = ui_colors(cx);
        let text = match dialog {
            UpdateDialog::Checking => "Checking GitHub Releases…".into(),
            UpdateDialog::Offer(offer, true) => format!("Keybred {} → {}\n\n{}", crate::version(), offer.version, offer.notes),
            UpdateDialog::Offer(offer, false) => format!("Keybred {} → {}\nDownload this update from GitHub.\n\n{}", crate::version(), offer.version, offer.notes),
            UpdateDialog::Downloading => "Downloading and verifying the update…".into(),
            UpdateDialog::Ready(_) => "Update ready. Restarting closes running terminals and restores your workspace on the next launch.".into(),
            UpdateDialog::Message(message) => message.clone(),
        };
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .flex_col()
            .p_4()
            .gap_3()
            .child(
                div()
                    .id("release-notes")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&updates.notes_scroll)
                    .child(text),
            )
            .child(div().flex().flex_wrap().justify_end().gap_2().children(
                dialog.buttons().iter().enumerate().map(
                    |(index, &(label, choice))| {
                        settings::key_button(
                            cx,
                            ("release-action", index),
                            label,
                            "Enter when selected",
                        )
                        .bg(rgb(if index == updates.selected {
                            colors.hover
                        } else {
                            colors.raised
                        }))
                        .on_click(cx.listener(
                            move |view, _, window, cx| {
                                view.choose_update(choice, window, cx);
                            },
                        ))
                    },
                ),
            ));
        Some(self.dialog(Kind::Update, "Keybred Updates", body, cx))
    }
}
