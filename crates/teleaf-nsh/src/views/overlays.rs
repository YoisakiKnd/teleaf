use super::*;
use teleaf_core::{
    CoreState,
    instant_view::{Kind, State},
    store::{InlineButton, InlineButtonKind, LinkItem},
};

mod choices;

pub fn dismiss(b: Bridge, open: Layer) {
    let next = b.read(D::default(), |s| {
        if s.active_overlay() != Some(open) {
            return None;
        }
        Some(match open {
            Layer::Proxy if s.proxy.form.is_some() => Action::ProxyCancelForm,
            Layer::Settings if s.parity.storage_confirmation => Action::CancelStorage,
            Layer::InstantView => Action::CloseInstantView,
            _ => Action::Cancel,
        })
    });
    if let Some(action) = next {
        b.action(action);
    }
}

pub fn sheet(b: Bridge, title: &str, body: View, close: impl Fn() + Copy + 'static) -> Dialog {
    card(b, title, body, None, close)
}
fn card(
    b: Bridge,
    title: &str,
    body: View,
    layer: Option<Layer>,
    close: impl Fn() + Copy + 'static,
) -> Dialog {
    let full = layer == Some(Layer::InstantView);
    let (title, compact) = if layer == Some(Layer::Choice) {
        b.read(D::default(), choices::header)
            .unwrap_or((title, false))
    } else {
        (title, layer == Some(Layer::DeleteConfirm))
    };
    let sending = layer == Some(Layer::Attachments);
    let max_width = if compact {
        420.
    } else if sending {
        464.
    } else {
        560.
    };
    let header = if sending {
        attachments::header(b, close)
    } else {
        row().child(heading(title).flex_1().truncate()).child(
            icon_btn(Icon::Close, "关闭", close)
                .label("关闭")
                .test_id("dismiss"),
        )
    };
    let ime = use_context::<Ime>();
    nsh_base::dialog()
        .animation(ModalAnimation::Fade)
        .presentation(if full {
            ModalPresentation::FullScreen
        } else {
            ModalPresentation::FormSheet
        })
        .close_on_escape(false)
        .on_cancel(move || {
            if !ime.is_some_and(|ime| ime.0.get_untracked()) {
                close();
            }
        })
        .child(
            keyboard_avoiding_view()
                .bg(nsh_core::color::rgba(0x08120f70))
                .justify_center()
                .text_color(INK)
                .text_size(px(15.))
                .child(
                    view()
                        .w_full()
                        .h_full()
                        .max_h(move || {
                            if sending {
                                attachments::height(b)
                            } else {
                                px(if full {
                                    4000.
                                } else if compact {
                                    320.
                                } else {
                                    580.
                                })
                            }
                        })
                        .bg(PANEL)
                        .rounded_xl()
                        .max_w(px(if full { 4000. } else { max_width }))
                        .self_center()
                        .p_3()
                        .gap_3()
                        .child(header)
                        .child(dynamic(move || {
                            b.error
                                .get()
                                .or_else(|| {
                                    b.read(D::NOTICE, |s| {
                                        if s.notice_error { notice_text(s) } else { None }
                                    })
                                })
                                .map(|msg| {
                                    note(msg)
                                        .text_color(DANGER)
                                        .on_press(move || b.error.set(None))
                                })
                        }))
                        .child(body),
                ),
        )
}

pub fn dialog(b: Bridge, open: Layer, in_chat: Signal<bool>) -> Dialog {
    let (title, panel) = match open {
        Layer::QuickSwitcher => ("快速切换", quick_switcher::panel(b, in_chat)),
        Layer::Settings => unreachable!("settings owns its dialog"),
        Layer::Attachments => ("发送附件", attachments::panel(b)),
        Layer::Topics => ("论坛话题", topics::panel(b)),
        Layer::Forward => ("转发到", modals::forward(b)),
        Layer::DeleteConfirm => ("删除消息", modals::delete(b)),
        Layer::InstantView => ("即时阅读", reader(b)),
        Layer::Choice => {
            // A delayed pack or invite can replace another choice on the same
            // layer. Don't rebuild a virtualized grid for file progress or
            // selection updates within the current prompt.
            let route = computed(move || b.read(D::OVERLAY, choices::Route::current)).get();
            let title = b.read(D::default(), |s| {
                s.choice
                    .as_ref()
                    .map(|c| c.title.clone())
                    .unwrap_or_default()
            });
            let panel = if let Some((set, installed)) = route.pack {
                // A reused list with the same viewport won't emit an initial
                // viewable-items event for the new pack's cells.
                stickers::pack(b, set, installed).key(format!("pack-{set}-{}", route.generation))
            } else {
                provide_context(route);
                choice(b).key(format!("choice-{}", route.generation))
            };
            return card(b, &title, panel, Some(open), move || route.dismiss(b));
        }
        Layer::LinkPicker => ("链接与提及", links(b)),
        Layer::InlinePicker => ("Bot 按钮", inline(b)),
        Layer::PollCreator => ("发起投票", poll_creator(b)),
        Layer::Contacts => ("通讯录与新建", social::contacts_panel(b, in_chat)),
        Layer::FolderEditor => ("编辑聊天文件夹", social::folder_editor_panel(b)),
        Layer::ScheduledMessages => ("定时消息队列", scheduled_messages_panel(b)),
        Layer::StoryViewer => ("活跃故事", story_viewer_panel(b)),
        Layer::Help => ("快捷键与使用指南", help(b)),
        Layer::Folders => ("切换会话分组", folders(b)),
        Layer::Proxy | Layer::ActionMenu | Layer::Stickers | Layer::Preview | Layer::ChatInfo => {
            unreachable!("not a native dialog")
        }
    };
    card(b, title, panel, Some(open), move || dismiss(b, open))
}

fn poll_creator(b: Bridge) -> View {
    let initial = b.read(D::default(), |s| s.poll_creator.clone());
    let (q0, opts0, anon0, multi0, quiz0, corr0, exp0, force_reg, force_quiz) = initial
        .map(|p| {
            (
                p.question,
                p.options,
                p.is_anonymous,
                p.allows_multiple_answers,
                p.is_quiz,
                p.correct_option,
                p.explanation,
                p.force_regular,
                p.force_quiz,
            )
        })
        .unwrap_or_else(|| {
            (
                String::new(),
                vec![String::new(), String::new()],
                true,
                false,
                false,
                0,
                String::new(),
                false,
                false,
            )
        });
    let question = signal(q0);
    let options = signal(opts0);
    let is_anonymous = signal(anon0);
    let allows_multiple = signal(multi0);
    let is_quiz = signal(quiz0);
    let correct_option = signal(corr0);
    let explanation = signal(exp0);
    let sync_core = move || {
        b.dispatch(Cmd::UpdatePollCreator {
            question: question.get_untracked(),
            options: options.get_untracked(),
            is_anonymous: is_anonymous.get_untracked(),
            allows_multiple_answers: allows_multiple.get_untracked(),
            is_quiz: is_quiz.get_untracked(),
            correct_option: correct_option.get_untracked(),
            explanation: explanation.get_untracked(),
        });
    };
    view()
        .flex_1()
        .gap_2()
        .test_id("poll-creator")
        .child(
            scroll().flex_1().child(
                view()
                    .gap_2()
                    .child(note("投票问题"))
                    .child(
                        field("输入问题…")
                            .auto_focus(true)
                            .max_length(255)
                            .test_id("poll-question")
                            .value(move || question.get())
                            .on_change(move |v: &str| {
                                question.set(v.to_owned());
                                sync_core();
                            }),
                    )
                    .child(note("投票选项（2–10 项）"))
                    .child(dynamic(move || {
                        let opts = options.get();
                        let len = opts.len();
                        let quiz_on = is_quiz.get();
                        let cur_correct = correct_option.get().min(len.saturating_sub(1));
                        let mut col = view().gap_1();
                        for (i, val) in opts.into_iter().enumerate() {
                            col = col.child(
                                row()
                                    .gap_1()
                                    .items_center()
                                    .child(quiz_on.then(|| {
                                        chip(
                                            if cur_correct == i {
                                                "正解"
                                            } else {
                                                "设正解"
                                            },
                                            cur_correct == i,
                                            move || {
                                                correct_option.set(i);
                                                sync_core();
                                            },
                                        )
                                        .test_id(&format!("poll-correct-{i}"))
                                    }))
                                    .child(
                                        field(&format!("选项 {}", i + 1))
                                            .flex_1()
                                            .max_length(100)
                                            .test_id(&format!("poll-opt-{i}"))
                                            .value(val)
                                            .on_change(move |v: &str| {
                                                options.update(|list| {
                                                    if let Some(slot) = list.get_mut(i) {
                                                        *slot = v.to_owned();
                                                    }
                                                });
                                                sync_core();
                                            }),
                                    )
                                    .child((len > 2).then(|| {
                                        icon_btn(Icon::Trash, "移除选项", move || {
                                            options.update(|list| {
                                                if list.len() > 2 && i < list.len() {
                                                    list.remove(i);
                                                }
                                            });
                                            sync_core();
                                        })
                                    })),
                            );
                        }
                        if len < 10 {
                            col = col.child(
                                button("+ 添加选项", move || {
                                    options.update(|list| {
                                        if list.len() < 10 {
                                            list.push(String::new());
                                        }
                                    });
                                    sync_core();
                                })
                                .self_start()
                                .test_id("poll-add-opt"),
                            );
                        }
                        col
                    }))
                    .child(dynamic(move || {
                        let anon = is_anonymous.get();
                        let multi = allows_multiple.get();
                        let quiz = is_quiz.get();
                        view()
                            .gap_1()
                            .child(
                                toggle_switch("匿名投票", anon, move || {
                                    is_anonymous.set(!anon);
                                    sync_core();
                                })
                                .test_id("poll-anon"),
                            )
                            .child((!quiz).then(|| {
                                toggle_switch("允许多选", multi, move || {
                                    allows_multiple.set(!multi);
                                    sync_core();
                                })
                                .test_id("poll-multi")
                            }))
                            .child((!force_reg && !force_quiz).then(|| {
                                toggle_switch("测验模式（Quiz）", quiz, move || {
                                    is_quiz.set(!quiz);
                                    if !quiz {
                                        allows_multiple.set(false);
                                    }
                                    sync_core();
                                })
                                .test_id("poll-quiz")
                            }))
                    }))
                    .child(when(
                        move || is_quiz.get(),
                        move || {
                            view().gap_1().child(note("测验解析（选填）")).child(
                                field("答错或答对后显示的说明…")
                                    .max_length(200)
                                    .test_id("poll-explanation")
                                    .value(move || explanation.get())
                                    .on_change(move |v: &str| {
                                        explanation.set(v.to_owned());
                                        sync_core();
                                    }),
                            )
                        },
                    )),
            ),
        )
        .child(
            row().justify_end().gap_2().child(cancel(b)).child(
                btn_primary("发起投票", move || {
                    sync_core();
                    b.dispatch(Cmd::SubmitPollCreator);
                })
                .test_id("poll-submit"),
            ),
        )
}

fn scheduled_messages_panel(b: Bridge) -> View {
    view()
        .flex_1()
        .gap_2()
        .test_id("scheduled-messages")
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::OVERLAY, |s| {
                if s.security.scheduled_messages.is_empty() {
                    return view()
                        .py_8()
                        .items_center()
                        .child(note("当前会话暂无待发定时消息"));
                }
                view()
                    .gap_2()
                    .children(s.security.scheduled_messages.iter().map(|m| {
                        let mid = m.id;
                        let when_label = if m.when_online {
                            "对方在线时发送".into()
                        } else if let Some(ts) = m.send_date
                            && let Some(st) = teleaf_core::calendar::local(i64::from(ts))
                        {
                            format!("定时 {} {}", st.date(), st.time())
                        } else {
                            "定时发送".into()
                        };
                        let next_hour = m
                            .send_date
                            .unwrap_or_else(|| teleaf_core::store::unix_now() as i32)
                            .saturating_add(3600);
                        view()
                            .p_3()
                            .rounded_xl()
                            .bg(FIELD)
                            .gap_1()
                            .child(text(m.text.clone()).text_size(px(13.5)))
                            .child(note(when_label).text_color(ACCENT))
                            .child(
                                row()
                                    .gap_1()
                                    .child(btn_primary("立即发送", move || {
                                        b.dispatch(Cmd::SendScheduledNow(mid))
                                    }))
                                    .child(button("推迟 1 小时", move || {
                                        b.dispatch(Cmd::RescheduleMessage {
                                            message_id: mid,
                                            send_date: next_hour,
                                        })
                                    }))
                                    .child(btn_danger("删除", move || {
                                        b.dispatch(Cmd::DeleteScheduledMessage(mid))
                                    })),
                            )
                    }))
            })
        })))
}

fn story_viewer_panel(b: Bridge) -> View {
    view()
        .flex_1()
        .gap_3()
        .test_id("story-viewer")
        .child(dynamic(move || {
            b.read(D::OVERLAY, |s| {
                let Some(viewer) = &s.calls.story_viewer else {
                    return view().child(note("故事已关闭"));
                };
                if viewer.loading {
                    return view().py_8().items_center().child(note("正在加载故事…"));
                }
                let total = viewer.stories.len();
                let Some(story) = viewer.stories.get(viewer.current) else {
                    return view()
                        .py_8()
                        .items_center()
                        .child(note("当前会话暂无活跃故事"));
                };
                let idx = viewer.current + 1;
                let media_stage =
                    if let (Some(fid), Some(path)) = (story.file_id, story.media_path.clone()) {
                        let key = (
                            fid,
                            480,
                            480,
                            teleaf_core::media::View {
                                preview: true,
                                ..Default::default()
                            },
                        );
                        let src = b.tile_source(key, path);
                        let is_video = story.is_video;
                        dynamic(move || match src.get() {
                            Some(pixels) => view()
                                .w_full()
                                .h(px(240.))
                                .rounded_xl()
                                .overflow_hidden()
                                .items_center()
                                .justify_center()
                                .child(
                                    image(pixels)
                                        .w_full()
                                        .h_full()
                                        .object_fit(nsh_core::ResizeMode::Contain)
                                        .test_id("story-image"),
                                )
                                .child(is_video.then(|| {
                                    note("视频故事封面")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(PANEL)
                                        .text_color(ACCENT)
                                }))
                                .into_element(),
                            None => note("正在解码故事画面…").into_element(),
                        })
                        .into_element()
                    } else {
                        icon_sized(
                            if story.is_video {
                                Icon::Play
                            } else {
                                Icon::Details
                            },
                            32.,
                            ACCENT,
                        )
                        .into_element()
                    };
                view()
                    .flex_1()
                    .gap_3()
                    .child(
                        row()
                            .justify_between()
                            .child(note(format!("第 {idx} / {total} 条")).text_color(ACCENT))
                            .child(note(if story.viewed { "已读" } else { "未读" })),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_h(px(220.))
                            .p_4()
                            .rounded_2xl()
                            .bg(FIELD)
                            .justify_center()
                            .items_center()
                            .gap_2()
                            .child(media_stage)
                            .child(
                                text(if story.caption.is_empty() {
                                    "（无文字说明）".into()
                                } else {
                                    story.caption.clone()
                                })
                                .text_size(px(15.)),
                            ),
                    )
                    .child(
                        row()
                            .justify_between()
                            .child(
                                button("上一条", move || b.dispatch(Cmd::StepStory(-1)))
                                    .disabled(viewer.current == 0)
                                    .test_id("story-prev"),
                            )
                            .child(
                                button("关闭", move || b.dispatch(Cmd::CloseStoryViewer))
                                    .test_id("story-close"),
                            )
                            .child(
                                btn_primary("下一条", move || b.dispatch(Cmd::StepStory(1)))
                                    .disabled(viewer.current + 1 >= total)
                                    .test_id("story-next"),
                            ),
                    )
            })
        }))
}

fn help(_b: Bridge) -> View {
    view().flex_1().gap_2().child(shortcuts())
}

pub(super) fn shortcuts() -> View {
    let section = |title: &'static str, items: &[(&'static str, &'static str)]| {
        view()
            .p_3()
            .gap_2()
            .rounded_xl()
            .bg(FIELD)
            .child(
                row()
                    .gap_1()
                    .child(icon_sized(Icon::Help, 15., ACCENT))
                    .child(
                        text(title)
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ACCENT),
                    ),
            )
            .children(items.iter().map(|(keys, desc)| {
                row()
                    .justify_between()
                    .gap_3()
                    .child(text(*desc).text_size(px(13.)).flex_1())
                    .child(
                        text(*keys)
                            .text_size(px(12.))
                            .font_family("monospace")
                            .px_2()
                            .py(px(2.))
                            .rounded_md()
                            .bg(PANEL)
                            .text_color(INK),
                    )
            }))
    };
    let show_advanced = signal(false);
    view().flex_1().gap_2().test_id("help").child(
        scroll().flex_1().child(
            view()
                .gap_3()
                .child(section(
                    "通用与导航",
                    &[
                        ("⌘/Ctrl + K", "全局搜索与快速切换会话（Tab 切换全局消息）"),
                        ("⌘/Ctrl + F", "在当前会话内搜索消息或按日期跳转"),
                        ("⌘/Ctrl + 0", "打开收藏夹 (Saved Messages)"),
                        ("⌘/Ctrl + B", "展开 / 收起会话侧栏"),
                        ("⌘/Ctrl + .", "打开 / 关闭会话详情"),
                        ("⌘/Ctrl + ,", "打开应用设置"),
                        ("Alt + ↑ / ↓", "切换上 / 下一个会话"),
                        ("Ctrl + Tab", "切换会话分组"),
                    ],
                ))
                .child(section(
                    "输入、格式与媒体",
                    &[
                        ("Enter / Shift+Enter", "发送消息 / 插入换行"),
                        ("空输入框按 ↑", "编辑自己发送的上一条消息"),
                        ("⌘/Ctrl + ⇧B / I / U", "粗体 / 斜体 / 下划线"),
                        ("⌘/Ctrl + ⇧X / ⇧P", "删除线 / 剧透遮罩"),
                        ("⌘/Ctrl + O / ⇧O", "发送文件 / 发送照片"),
                        ("⌘/Ctrl + V", "直接粘贴截图或文件进入附件预览"),
                        ("⌘/Ctrl + Enter", "在附件预览弹窗中立即发送"),
                        (
                            "← / → / + / - / 0 / Space",
                            "大图预览翻页 / 缩放 / 动图暂停",
                        ),
                    ],
                ))
                .child(
                    view()
                        .rounded_xl()
                        .bg(FIELD)
                        .overflow_hidden()
                        .child(
                            row()
                                .px_3()
                                .py_2()
                                .hover(|s| s.bg(SURFACE_HOVER))
                                .on_press(move || show_advanced.update(|v| *v = !*v))
                                .child(
                                    text("进阶：键盘单键导航（可选）")
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(MUTED)
                                        .flex_1(),
                                )
                                .child(dynamic(move || {
                                    icon_sized(
                                        if show_advanced.get() {
                                            Icon::ChevronUp
                                        } else {
                                            Icon::ChevronDown
                                        },
                                        15.,
                                        MUTED,
                                    )
                                })),
                        )
                        .child(when(
                            move || show_advanced.get(),
                            move || {
                                section(
                                    "未聚焦输入框时的单键流",
                                    &[
                                        ("↑ / ↓  或  K / J", "上下选择时间线消息"),
                                        ("R / E / F / D", "回复 / 编辑 / 转发 / 删除选中消息"),
                                        ("C / X / ⇧V", "复制文字 / 表情回应 / 开启多选"),
                                        ("V / O / ⇧E", "大图预览 / 外部打开 / 另存为"),
                                        ("⇧J / B / P", "跳转引用 / 返回原位置 / 跳至置顶"),
                                        ("F7 / F8 / F9", "粘贴剪贴板 / 发送附件 / 代理设置"),
                                    ],
                                )
                            },
                        )),
                ),
        ),
    )
}

fn folders(b: Bridge) -> View {
    view()
        .flex_1()
        .gap_2()
        .test_id("folders")
        .child(
            row()
                .justify_between()
                .child(note("点击切换分组，自定义文件夹支持编辑与排序"))
                .child(
                    btn_primary("+ 新建文件夹", move || {
                        b.dispatch(Cmd::OpenFolderEditor(None))
                    })
                    .test_id("folder-create-btn"),
                ),
        )
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::CHAT_LIST | D::OVERLAY, |s| {
                let folder_ids: Vec<i32> = s
                    .store
                    .folders
                    .iter()
                    .filter_map(|f| match f.list {
                        teleaf_core::store::ChatList::Folder(id) => Some(id),
                        _ => None,
                    })
                    .collect();
                view()
                    .gap_2()
                    .children(s.store.chat_lists().into_iter().enumerate().map(
                        |(i, (list, title))| {
                            let active = s.store.selected_list == list;
                            let unread = s.store.list_unread(list);
                            let custom_id = match list {
                                teleaf_core::store::ChatList::Folder(id) => Some(id),
                                _ => None,
                            };
                            let custom_pos =
                                custom_id.and_then(|id| folder_ids.iter().position(|&x| x == id));
                            let mut item = row()
                                .px_3()
                                .py_2()
                                .gap_2()
                                .rounded_xl()
                                .bg(if active { ACTIVE } else { FIELD })
                                .hover(|s| s.bg(SURFACE_HOVER))
                                .test_id(&format!("pick-folder-{i}"))
                                .on_press(move || {
                                    batch(|| {
                                        b.dispatch(Cmd::SelectFolder(i));
                                        b.action(Action::Cancel);
                                    })
                                })
                                .child(icon_sized(Icon::Folder, 18., ACCENT))
                                .child(
                                    text(title)
                                        .flex_1()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM),
                                );
                            if let (Some(fid), Some(pos)) = (custom_id, custom_pos) {
                                let ids_up = folder_ids.clone();
                                let ids_down = folder_ids.clone();
                                if pos > 0 {
                                    item = item.child(icon_btn(
                                        Icon::ChevronUp,
                                        "上移",
                                        move || {
                                            let mut next = ids_up.clone();
                                            next.swap(pos, pos - 1);
                                            b.dispatch(Cmd::ReorderChatFolders(next));
                                        },
                                    ));
                                }
                                if pos + 1 < folder_ids.len() {
                                    item = item.child(icon_btn(
                                        Icon::ChevronDown,
                                        "下移",
                                        move || {
                                            let mut next = ids_down.clone();
                                            next.swap(pos, pos + 1);
                                            b.dispatch(Cmd::ReorderChatFolders(next));
                                        },
                                    ));
                                }
                                item = item.child(
                                    button("编辑", move || {
                                        b.dispatch(Cmd::OpenFolderEditor(Some(fid)))
                                    })
                                    .test_id(&format!("edit-folder-{fid}")),
                                );
                            }
                            if unread > 0 {
                                item = item.child(
                                    note(unread.to_string())
                                        .px_2()
                                        .py(px(1.))
                                        .rounded_full()
                                        .bg(BRAND)
                                        .text_color(ON_BRAND),
                                );
                            }
                            if active {
                                item = item.child(icon_sized(Icon::Check, 16., ACCENT));
                            }
                            item
                        },
                    ))
            })
        })))
        .child(row().justify_end().child(cancel(b)))
}

fn choice(b: Bridge) -> View {
    view()
        .flex_1()
        .test_id("choice")
        .child(dynamic(move || choices::panel(b)))
}
fn links(b: Bridge) -> View {
    view()
        .flex_1()
        .test_id("links")
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::OVERLAY, |s| {
                let chat = s.store.active_chat;
                Some(
                    view()
                        .gap_2()
                        .children(s.link_picker.as_ref()?.items.iter().enumerate().map(
                            |(i, item)| {
                                let (glyph, kind, target) = match item {
                                    LinkItem::InstantView(url) => {
                                        (Icon::Details, "即时阅读", url.as_str())
                                    }
                                    LinkItem::Url(url) => {
                                        (Icon::External, "打开链接", url.as_str())
                                    }
                                    LinkItem::Mention(name) => {
                                        (Icon::User, "打开会话", name.as_str())
                                    }
                                    LinkItem::Tag(tag) => (Icon::Search, "搜索标签", tag.as_str()),
                                };
                                let expected = item.clone();
                                row()
                                    .px_3()
                                    .py_2()
                                    .gap_3()
                                    .rounded_xl()
                                    .bg(FIELD)
                                    .hover(|s| s.bg(SURFACE_HOVER))
                                    .test_id(&format!("link-{i}"))
                                    .on_press(move || {
                                        if b.read(D::default(), |s| {
                                            s.active_overlay() == Some(Layer::LinkPicker)
                                                && s.store.active_chat == chat
                                                && s.link_picker
                                                    .as_ref()
                                                    .and_then(|p| p.items.get(i))
                                                    == Some(&expected)
                                        }) {
                                            b.dispatch(Cmd::ChooseLink(i));
                                        }
                                    })
                                    .child(icon_sized(glyph, 18., ACCENT))
                                    .child(
                                        view()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .gap(px(2.))
                                            .child(
                                                text(target.to_owned())
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::MEDIUM),
                                            )
                                            .child(note(kind)),
                                    )
                            },
                        )),
                )
            })
        })))
}
fn inline(b: Bridge) -> View {
    view()
        .flex_1()
        .test_id("inline-picker")
        .child(scroll().flex_1().child(dynamic(move || {
            b.read(D::OVERLAY | D::TIMELINE | D::ACTIVE_CHAT, |s| {
                let chat = s.store.active_chat;
                let message_id = s.inline_picker.as_ref()?.message;
                let keyboard = keyboard(s, message_id);
                if keyboard.is_empty() {
                    return Some(view().child(note("这条消息的按钮已不可用")));
                }
                Some(
                    view()
                        .gap_3()
                        .children(keyboard.iter().enumerate().map(|(r, keys)| {
                            row().flex_wrap().items_stretch().children(
                                keys.iter().enumerate().map(|(col, item)| {
                                    inline_key(b, chat, message_id, r, col, item)
                                }),
                            )
                        })),
                )
            })
        })))
}

fn keyboard(s: &CoreState, message_id: i64) -> &[Vec<InlineButton>] {
    s.active_messages()
        .iter()
        .find(|m| m.id == message_id)
        .map(|m| m.info.extras().inline_keyboard.as_slice())
        .unwrap_or_default()
}

fn inline_key(
    b: Bridge,
    chat: Option<i64>,
    message_id: i64,
    r: usize,
    col: usize,
    item: &InlineButton,
) -> View {
    use InlineButtonKind::*;
    let valid = |url: &str| url.starts_with("https://") && teleaf_core::text::web_url(url);
    let (glyph, kind, enabled) = match &item.kind {
        CopyText(_) => (Icon::Copy, "复制文本", true),
        Url(url) => (Icon::External, "打开链接", !url.is_empty()),
        WebApp(url) => (Icon::External, "打开应用", valid(url)),
        LoginUrl(url) => (Icon::External, "登录链接", valid(url)),
        SwitchInline(_) => (Icon::Search, "内联查询", true),
        Callback(_) => (Icon::Reply, "发送回调", true),
        Other => (Icon::Alert, "暂不支持", false),
    };
    let expected = item.clone();
    view()
        .flex_1()
        .min_w(px(126.))
        .max_w(percentage(1.))
        .min_h(px(52.))
        .px_3()
        .py_2()
        .gap_1()
        .rounded_xl()
        .bg(FIELD)
        .hover(|s| s.bg(SURFACE_HOVER))
        .test_id(&format!("inline-{r}-{col}"))
        .disabled(!enabled)
        .disabled_style(|s| s.opacity(0.55))
        .child(
            text(item.text.clone())
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM),
        )
        .child(
            row()
                .gap_1()
                .child(icon_sized(glyph, 14., ACCENT))
                .child(note(kind)),
        )
        .on_press(move || {
            // A Bot can replace its markup while the picker is open.
            if b.read(D::default(), |s| {
                s.active_overlay() == Some(Layer::InlinePicker)
                    && s.store.active_chat == chat
                    && s.inline_picker
                        .as_ref()
                        .is_some_and(|p| p.message == message_id)
                    && keyboard(s, message_id)
                        .get(r)
                        .and_then(|keys| keys.get(col))
                        == Some(&expected)
            }) {
                b.dispatch(Cmd::TriggerInlineButton {
                    message_id,
                    row: r,
                    col,
                });
            }
        })
}
fn blocks(s: &CoreState) -> Option<&[teleaf_core::instant_view::Block]> {
    match &s.instant_view.as_ref()?.state {
        State::Ready(article) => Some(&article.blocks),
        _ => None,
    }
}
fn reader(b: Bridge) -> View {
    view()
        .flex_1()
        .gap_2()
        .w_full()
        .max_w(px(680.))
        .self_center()
        .test_id("reader")
        .child(
            row()
                .justify_between()
                .child(dynamic(move || {
                    b.read(D::OVERLAY, |s| match &s.instant_view.as_ref()?.state {
                        State::Loading => Some(note("正在载入文章…")),
                        State::Failed => {
                            Some(note("无法获取文章，请使用浏览器").text_color(DANGER))
                        }
                        State::Ready(a) if a.partial => Some(note("部分排版或媒体须在浏览器查看")),
                        _ => None,
                    })
                }))
                .child(
                    row()
                        .gap_1()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .bg(FIELD)
                        .hover(|s| s.bg(SURFACE_HOVER))
                        .on_press(move || b.action(Action::OpenInstantViewBrowser))
                        .child(icon_sized(Icon::External, 14., ACCENT))
                        .child(note("在浏览器中打开").text_color(ACCENT)),
                ),
        )
        .child(
            list(
                move || b.read(D::OVERLAY, |s| blocks(s).map_or(0, |v| v.len())),
                move |at| {
                    dynamic(move || {
                        let index = at.index();
                        b.read(D::OVERLAY, |s| {
                            let block = blocks(s)?.get(index)?;
                            let label = block.text.clone();
                            let indent = px(f32::from(block.indent) * 14.);
                            let item: AnyElement = match block.kind {
                                Kind::Title => heading(label)
                                    .text_size(px(24.))
                                    .py_2()
                                    .ml(indent)
                                    .selectable(true)
                                    .into_element(),
                                Kind::Heading => heading(label)
                                    .text_size(px(17.5))
                                    .pt_3()
                                    .pb_1()
                                    .ml(indent)
                                    .selectable(true)
                                    .into_element(),
                                Kind::Body => text(label)
                                    .text_size(px(15.))
                                    .py_1()
                                    .ml(indent)
                                    .selectable(true)
                                    .into_element(),
                                Kind::Muted => note(label)
                                    .text_size(px(13.))
                                    .py_1()
                                    .ml(indent)
                                    .into_element(),
                                Kind::Divider => {
                                    view().my_3().h(px(1.)).w_full().bg(DIVIDER).into_element()
                                }
                                Kind::Quote => view()
                                    .my_1()
                                    .ml(indent)
                                    .pl_3()
                                    .py_2()
                                    .pr_2()
                                    .rounded_md()
                                    .bg(FIELD)
                                    .border_l(px(3.))
                                    .border_l_color(BRAND)
                                    .child(
                                        text(label)
                                            .italic()
                                            .text_size(px(14.5))
                                            .text_color(INK)
                                            .selectable(true),
                                    )
                                    .into_element(),
                                Kind::Code => view()
                                    .my_1()
                                    .ml(indent)
                                    .p_3()
                                    .rounded_xl()
                                    .bg(CODE_BG)
                                    .child(
                                        text(label)
                                            .text_size(px(13.))
                                            .font_family("monospace")
                                            .selectable(true),
                                    )
                                    .into_element(),
                            };
                            Some(item)
                        })
                    })
                },
            )
            .estimated_item_size(px(65.))
            .flex_1(),
        )
}

fn notice_text(s: &CoreState) -> Option<String> {
    let msg = s.notice.as_deref()?;
    let text = if s.proxy.status.as_deref() == Some(msg) {
        proxy::status_text(msg)
    } else {
        msg
    };
    Some(text.to_owned())
}

#[test]
fn proxy_notice_matches_the_panel_without_rewriting_other_notices() {
    let mut s = CoreState::new(
        teleaf_core::auth::AuthFlow::empty(),
        std::sync::Arc::new(crate::host::NativeHost::new(None).0),
    );
    for (raw, native) in [
        ("代理测速超时，按 t 重试", "代理测速超时，请重新测速"),
        (
            "连接代理超时，按 F9 检查端口或切换直连",
            "连接代理超时，请检查端口或切换直连",
        ),
        (
            "已从环境变量 TG_PROXY 预填代理，按 Enter 保存并启用",
            "已从环境变量 TG_PROXY 预填代理",
        ),
    ] {
        s.notice = Some(raw.into());
        s.proxy.status = None;
        assert_eq!(notice_text(&s).as_deref(), Some(raw));
        s.proxy.status = s.notice.clone();
        assert_eq!(notice_text(&s).as_deref(), Some(native));
    }
}

pub fn notices(b: Bridge) -> AnyElement {
    use nsh_base::{Anchor, ToastManager, ToastMotion, ToastOptions, toast, toast_stack};
    use std::time::{Duration, Instant};
    let motion = ToastMotion::default();
    let manager = stored(ToastManager::new(motion));
    let rev = signal(0u64);
    let notice = computed(move || {
        b.error
            .get()
            .map(|s| (s, true))
            .or_else(|| b.read(D::NOTICE, |s| Some((notice_text(s)?, s.notice_error))))
    });
    effect(move || {
        let Some(value) = notice.get() else {
            let dismissed = manager.with(|m| !m.dismiss_all(Instant::now()).is_empty());
            if dismissed {
                rev.update(|r| *r += 1);
                spawn(async move {
                    timer_until(Instant::now() + motion.exit_duration).await;
                    manager.with(|m| m.advance(Instant::now(), false));
                    rev.update(|r| *r += 1);
                });
            }
            return;
        };
        let timeout = Duration::from_secs(4);
        manager.with(|m| {
            m.push(
                (),
                value,
                ToastOptions::timeout(Some(timeout)),
                Instant::now(),
            )
        });
        rev.update(|r| *r += 1);
        spawn(async move {
            for delay in [motion.duration, timeout, motion.exit_duration] {
                timer_until(Instant::now() + delay).await;
                manager.with(|m| m.advance(Instant::now(), false));
                rev.update(|r| *r += 1);
            }
            if b.error.get_untracked().is_some() {
                b.error.set(None);
            }
        });
    });
    toast_stack()
        .placement(Anchor::BottomCenter)
        .close_on_escape(false)
        .absolute()
        .bottom(px(84.))
        .w(px(320.))
        .self_center()
        .child(dynamic(move || {
            rev.get();
            manager.with(|m| {
                let (_, (msg, error), phase) = m.iter().next()?;
                Some(
                    toast().transition_status(phase).child(
                        view()
                            .test_id("notice")
                            .bg(PANEL)
                            .p_3()
                            .rounded_xl()
                            .child(text(msg.clone()).text_color(if *error { DANGER } else { INK })),
                    ),
                )
            })
        }))
        .into_element()
}
