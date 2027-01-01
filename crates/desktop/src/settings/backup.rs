use super::*;
use crate::session::{LibraryChanged, alert};
use gpui_kit::{
    ClipboardItem, SharedString,
    component::{
        checkbox::Checkbox,
        dialog::DialogFooter,
        input::{Textarea, TextareaState},
    },
};
use hub_core::import_export::{self, BackupPayload};
use std::path::PathBuf;

impl Settings {
    pub(super) fn export(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.locked(cx) {
            return;
        }
        self.operation = Some(Operation::Export);
        self.error = None;
        let s = self.session.read(cx);
        let core = s.hub.clone();
        let job = s.runtime.spawn(async move {
            let data = import_export::export_data(core.pool()).await?;
            serde_json::to_string_pretty(&data).map_err(|_| AppError::ExportFailed("JSON".into()))
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = job.await.map_err(failed_task).and_then(|v| v);
            let _ = this.update_in(cx, |this, w, cx| {
                this.operation = None;
                match result {
                    Err(error) => this.error = Some(this.locale(cx).error(&error)),
                    Ok(text) => preview(&this.session, text, w, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn preview(session: &Entity<Session>, text: String, w: &mut Window, cx: &mut App) {
    let l = session.read(cx).locale;
    let content = SharedString::from(text);
    let cutoff = content.floor_char_boundary(65536.min(content.len()));
    let short = cutoff < content.len();
    let preview = cx.new(|cx| {
        TextareaState::new(w, cx)
            .rows(12)
            .default_value(content[..cutoff].to_owned())
    });
    let session = session.clone();
    w.open_dialog(cx, move |d, w, cx| {
        let copy = content.clone();
        let save = content.clone();
        let session = session.clone();
        d.title(l.tr("导出数据", "Export data"))
            .centered()
            .width(w.rem_size() * 48.)
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(l.tr(
                        "查看或下载完整备份内容。",
                        "Review or download a full backup payload.",
                    )),
            )
            .child(
                Textarea::new(&preview)
                    .readonly(true)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_xs()
                    .h((w.viewport_size().height * 0.6).min(w.rem_size() * 32.))
                    .aria_label(l.tr("备份预览", "Backup preview")),
            )
            .when(short, |d| {
                d.child(l.tr(
                    "仅预览前 64 KiB，复制和另存均使用完整数据。",
                    "Preview limited to 64 KiB. Copy and Save As include the full backup.",
                ))
            })
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("save-backup")
                            .icon(IconName::Download)
                            .label(l.tr("下载导出", "Download export"))
                            .on_click(move |_, w, cx| save_as(&session, save.clone(), w, cx)),
                    )
                    .child(
                        Button::new("copy-backup")
                            .primary()
                            .label(l.tr("复制", "Copy"))
                            .on_click(move |_, w, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.to_string()));
                                w.push_notification(
                                    Notification::success(l.tr("已复制备份", "Backup copied")),
                                    cx,
                                );
                            }),
                    ),
            )
    });
}

fn save_as(session: &Entity<Session>, text: SharedString, w: &mut Window, cx: &mut App) {
    let s = session.read(cx);
    let l = s.locale;
    let handle = w.window_handle();
    let runtime = s.runtime.clone();
    let dir = if s.hub.is_isolated() {
        s.files
            .sandbox
            .as_ref()
            .map(|d| d.path().to_owned())
            .or_else(|| s.files.config.clone())
            .unwrap_or_else(std::env::temp_dir)
    } else {
        dirs::download_dir().unwrap_or_default()
    };
    let name = format!(
        "l4d2-server-hub-{}.json",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    );
    let picker = cx.prompt_for_new_path(&dir, Some(&name));
    cx.spawn(async move |cx| {
        let selected = match picker.await {
            Ok(Ok(path)) => Ok(path),
            _ => Err(AppError::ExportFailed("File picker unavailable".into())),
        };
        let result = match selected {
            Ok(path) => runtime
                .spawn(async move { write_selected(path, &text).await })
                .await
                .map_err(failed_task)
                .and_then(|r| r),
            Err(e) => Err(e),
        };
        cx.update(|cx| match result {
            Ok(false) => {}
            Ok(true) => alert(
                handle,
                Notification::success(l.tr("备份已保存", "Backup saved")),
                cx,
            ),
            Err(err) => alert(handle, Notification::error(l.error(&err)), cx),
        });
    })
    .detach();
}

pub(super) async fn write_selected(path: Option<PathBuf>, text: &str) -> AppResult<bool> {
    let Some(path) = path else {
        return Ok(false);
    };
    hub_core::write_export_file(&path, text).await?;
    Ok(true)
}

struct Import {
    session: Entity<Session>,
    input: Entity<TextareaState>,
    validated: Option<BackupPayload>,
    _change: Subscription,
    error: Option<&'static str>,
    busy: bool,
}

pub(super) fn import(session: &Entity<Session>, w: &mut Window, cx: &mut App) {
    let l = session.read(cx).locale;
    let input = cx.new(|cx| {
        TextareaState::new(w, cx)
            .rows(10)
            .placeholder(l.tr("在这里粘贴备份 JSON", "Paste backup JSON here"))
    });
    let editor = cx.new(|cx: &mut Context<Import>| {
        let change = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.validated = None;
                this.error = None;
                cx.notify();
            }
        });
        Import {
            input,
            validated: None,
            _change: change,
            session: session.clone(),
            error: None,
            busy: false,
        }
    });
    w.open_dialog(cx, move |dialog, w, cx| {
        let busy = editor.read(cx).busy;
        dialog
            .title(l.tr("导入数据", "Import data"))
            .centered()
            .width(w.rem_size() * 48.)
            .overlay_closable(false)
            .keyboard(!busy)
            .close_button(!busy)
            .child(editor.clone())
    });
}

impl Import {
    // Checking the warning validates this exact draft. Only the separate
    // import button can consume the validated payload.
    fn confirm(&mut self, checked: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.validated = None;
        self.error = None;
        cx.notify();
        let text = self.input.read(cx).value();
        if !checked || text.trim().is_empty() {
            return;
        }
        self.busy = true;
        let state = self.session.read(cx);
        let l = state.locale;
        let draft = text.clone();
        let job = state
            .runtime
            .spawn_blocking(move || import_export::parse_backup(&draft));
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(failed_task).and_then(|v| v);
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                if this.input.read(cx).value() == text {
                    match result {
                        Ok(data) => this.validated = Some(data),
                        Err(e) => this.error = Some(l.error(&e)),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn replace(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let state = self.session.read(cx);
        let l = state.locale;
        self.error = None;
        if state.editing
            || state.importing
            || state.saving
            || !state.joining.is_empty()
            || !state.starring.is_empty()
        {
            self.error = Some(l.tr(
                "请等待其他操作完成。",
                "Wait for the current operation to finish.",
            ));
            cx.notify();
            return;
        }
        let Some(payload) = self.validated.take() else {
            return;
        };
        self.busy = true;
        cx.notify();
        let owner = cx.weak_entity();
        let handle = w.window_handle();
        let dialog = w.active_dialog(cx);
        self.session.update(cx, |s, cx| {
            s.importing = true;
            s.generation += 1;
            s.reload.take();
            cx.emit(PreferencesChanged {
                network: true,
                imported: false,
            });
            cx.notify();
            let core = s.hub.clone();
            let job = s.runtime.spawn(async move { core.import(payload).await });
            cx.spawn(async move |session, cx| {
                let result = job.await.map_err(failed_task).and_then(|v| v);
                let _ = session.update(cx, |s, cx| {
                    s.importing = false;
                    match result {
                        Ok(imported) => {
                            let settings = imported.settings.clone();
                            s.library = imported.into();
                            s.sync_settings(settings, true, false, cx);
                            cx.emit(LibraryChanged);
                            let _ = handle.update(cx, |_, w, cx| {
                                if let Some(id) = dialog {
                                    w.close_dialog_by_id(id, cx);
                                }
                                w.push_notification(
                                    Notification::success(
                                        s.locale.tr("数据已导入", "Data imported"),
                                    ),
                                    cx,
                                );
                            });
                        }
                        Err(e) => {
                            let _ = owner.update(cx, |view, cx| {
                                view.busy = false;
                                view.error = Some(l.error(&e));
                                cx.notify();
                            });
                            cx.emit(PreferencesChanged {
                                network: true,
                                imported: false,
                            });
                            s.reload(handle, cx);
                            cx.notify();
                        }
                    }
                });
            })
            .detach();
        });
    }
}

impl Render for Import {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.session.read(cx).locale;
        let t = cx.theme();
        let confirmed = self.validated.is_some();
        let description = l.tr(
            "粘贴备份内容以替换当前本地数据。",
            "Paste a backup payload to replace local data.",
        );
        let confirm = l.tr(
            "我已知晓这会替换当前本地数据。",
            "I understand this will replace the current local data.",
        );
        let paste = Button::new("paste-backup")
            .small()
            .ghost()
            .label(l.tr("从剪贴板粘贴", "Paste from clipboard"))
            .disabled(self.busy)
            .on_click(cx.listener(move |this, _, w, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    this.input
                        .update(cx, |input, cx| input.set_value(text, w, cx));
                    this.validated = None;
                    this.error = None;
                } else {
                    this.error = Some(l.tr("剪贴板中没有文本。", "No text on the clipboard."));
                }
                cx.notify();
            }));
        let warning = Checkbox::new("validate-data")
            .checked(confirmed)
            .disabled(self.busy || self.input.read(cx).value().trim().is_empty())
            .label(confirm)
            .accessibility_label(confirm)
            .p_3()
            .w_full()
            .rounded(t.radius)
            .bg(t.danger.opacity(0.05))
            .border_1()
            .border_color(t.danger.opacity(0.3))
            .on_change(cx.listener(|this, value, _, cx| this.confirm(*value, cx)));
        let editor = Textarea::new(&self.input)
            .aria_label(l.tr("粘贴 JSON v1 备份", "Paste a JSON v1 backup"))
            .font_family(t.mono_font_family.clone())
            .text_xs()
            .h((w.viewport_size().height * 0.52)
                .min(w.rem_size() * 28.)
                .min((w.viewport_size().height - w.rem_size() * 19.).max(w.rem_size() * 6.)))
            .disabled(self.busy);
        v_flex().gap_3().text_sm()
            .child(h_flex().justify_between().gap_2().child(
                div().min_w_0().text_color(t.muted_foreground).child(description)
            ).child(paste))
            .child(editor)
            .child(warning)
            .when_some(self.validated.as_ref(), |v, data| {
                let groups = data.groups.len();
                let favorites = data.favorites.len();
                let history = data.history.len();
                let summary = match l {
                    Locale::Zh => format!("备份中有 {groups} 个分组、{favorites} 条收藏和 {history} 条历史记录。搜索历史和 Steam Key 会保留。"),
                    Locale::En => format!("Groups: {groups} · Favorites: {favorites} · History: {history}. Search history and the Steam key will be kept."),
                };
                v.child(div().text_color(t.muted_foreground).child(summary))
            })
            .when_some(self.error, |v, e| v.child(div().text_color(t.danger).child(e)))
            .child(
                h_flex().justify_end().gap_2()
                    .child(Button::new("cancel-import")
                        .label(l.tr("取消", "Cancel"))
                        .disabled(self.busy)
                        .on_click(|_, w, cx| w.close_dialog(cx)))
                    .child(Button::new("replace-data")
                        .primary().label(l.tr("导入 JSON", "Import JSON"))
                        .disabled(self.busy || !confirmed)
                        .loading(self.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.replace(w, cx)))),
            )
    }
}

pub(super) fn confirm_clear(session: &Entity<Session>, w: &mut Window, cx: &mut App) {
    let l = session.read(cx).locale;
    let session = session.clone();
    w.open_dialog(cx, move |d, _, _| {
        let session = session.clone();
        d.centered()
            .title(l.tr("清空日志", "Clear logs"))
            .child(l.tr(
                "将清空当前日志并移除应用的归档日志。",
                "Empty the current log and remove this app’s archived logs?",
            ))
            .footer(
                crate::theme::dialog_footer(l, false).child(
                    Button::new("confirm-clear-logs")
                        .danger()
                        .label(l.tr("清理", "Clear"))
                        .on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            logs(&session, true, w, cx);
                        }),
                ),
            )
    });
}

pub(super) fn logs(session: &Entity<Session>, clear: bool, w: &mut Window, cx: &mut App) {
    let s = session.read(cx);
    let dir = s.files.logs.clone();
    let l = s.locale;
    let handle = w.window_handle();
    let job = s.runtime.spawn(async move {
        if clear {
            hub_core::logging::clear_log_files_in_dir(&dir)
                .await
                .map(Some)
        } else {
            tokio::fs::create_dir_all(&dir)
                .await
                .map_err(|_| AppError::LogOperationFailed("Directory".into()))?;
            tokio::task::spawn_blocking(move || open::that_detached(dir))
                .await
                .map_err(failed_task)?
                .map_err(|_| AppError::LogOperationFailed("Folder".into()))?;
            Ok(None)
        }
    });
    cx.spawn(async move |cx| {
        let outcome = job.await.map_err(failed_task).and_then(|v| v);
        cx.update(|cx| match outcome {
            Ok(Some(n)) => alert(
                handle,
                Notification::success(if l == Locale::Zh {
                    format!("已清理 {n} 个日志文件")
                } else if n == 1 {
                    "Cleared one log file".into()
                } else {
                    format!("Cleared {n} log files")
                }),
                cx,
            ),
            Ok(None) => {}
            Err(err) => alert(handle, Notification::error(l.error(&err)), cx),
        });
    })
    .detach();
}
