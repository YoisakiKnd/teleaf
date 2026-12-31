use super::*;

pub(super) fn auth_field(frame: &mut Frame, app: &mut App, area: Rect, index: usize, label: &str) {
    let (value, position, masked, focused) = if let Some(form) = &app.auth.setup {
        (
            form.field(index).to_owned(),
            app.auth.setup_cursors[index],
            index != 0,
            form.focused == index,
        )
    } else {
        (
            app.auth.input_text().to_owned(),
            app.auth.cursor,
            app.auth.is_password(),
            true,
        )
    };
    let block = panel(label.to_owned(), focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    app.hit_targets.push((
        area,
        Target::Cursor(Editor::Auth(index), crate::text::cursor(&value, position)),
    ));
    editor(
        frame,
        app,
        inner,
        Editor::Auth(index),
        &value,
        position,
        masked,
    );
}

pub(super) fn shortcut_hint(app: &App, width: u16) -> &'static str {
    let active = app.active_overlay();
    let (wide, narrow) = if active == Some(ActiveOverlay::Proxy) {
        if app.proxy.form.is_some() {
            (
                "Tab 切换字段 · ←→ 选协议 · Enter 保存并启用 · Esc 取消",
                "Tab 切换 · ←→ 协议 · Enter 保存 · Esc",
            )
        } else {
            (
                "↑↓ 选择 · Enter 开关 · a 新增 · e 导入 · t 测速 · d 删除 · Esc 关闭",
                "↑↓ 选择 · Enter 开关 · a 新增 · Esc",
            )
        }
    } else if active == Some(ActiveOverlay::InstantView) {
        (
            "j/k 滚动 · PgUp/PgDn 翻页 · Home/End 首尾 · o 浏览器 · Esc/q 关闭",
            "j/k 滚动 · o 浏览器 · Esc/q 关闭",
        )
    } else if active == Some(ActiveOverlay::InlinePicker) {
        (
            "↑↓/jk 选择按钮 · Enter 触发 · Esc 关闭",
            "↑↓ 选择 · Enter 触发 · Esc",
        )
    } else if active == Some(ActiveOverlay::Choice) {
        (
            "↑↓ 选择 · Enter 确认 · Esc 返回",
            "↑↓ 选择 · Enter 确认 · Esc",
        )
    } else if active == Some(ActiveOverlay::LinkPicker) {
        (
            "↑↓/jk 选择链接或 @提及 · Enter 打开 · Esc 关闭",
            "↑↓ 选链接 · Enter 打开 · Esc",
        )
    } else if active == Some(ActiveOverlay::Topics) {
        (
            "↑↓/jk 选择话题 · Enter 进入话题 · Esc 关闭",
            "↑↓ 选话题 · Enter 进入 · Esc",
        )
    } else if active == Some(ActiveOverlay::QuickSwitcher) {
        (
            "输入筛选 · Tab 切换会话 / 全局消息 · ↑↓ 选择 · Enter 打开 · Esc 关闭",
            "Tab 会话/全局消息 · Enter 打开",
        )
    } else if active == Some(ActiveOverlay::Settings) {
        (
            "↑↓/Tab 选择 · Enter 操作 · p 代理 · t 配色 · F6 鼠标 · Esc/q 返回",
            "Tab 选择 · Enter 操作 · Esc/q",
        )
    } else if active == Some(ActiveOverlay::Help) {
        (
            "↑↓/jk 滚动 · PgUp/PgDn 翻页 · Esc 返回",
            "↑↓/jk 滚动 · Esc 返回",
        )
    } else if active == Some(ActiveOverlay::Folders) {
        (
            "↑↓/jk 选择 · Enter 切换分组 · Esc 返回",
            "↑↓ 选择 · Enter 切换 · Esc",
        )
    } else if active == Some(ActiveOverlay::ChatInfo) {
        (
            "↑↓ 滚动 · Tab 操作 · m 静音 · p 置顶 · / 搜索 · a 附件 · Esc 返回",
            "↑↓ 滚动 · Tab 操作 · Esc 返回",
        )
    } else if active == Some(ActiveOverlay::Attachments) {
        (
            "Space 选择 · Tab 切换 · F8 / Ctrl+Enter 发送 · Esc 返回",
            "Space 选择 · Tab 切换 · F8 发送 · Esc",
        )
    } else if active == Some(ActiveOverlay::Stickers) {
        (
            "方向键选择 · 点击/Enter 发送 · [ ] 切换贴纸包 · / 搜索",
            "↑↓ 选择 · Enter 发送 · [ ] 切换",
        )
    } else if matches!(
        active,
        Some(ActiveOverlay::ActionMenu | ActiveOverlay::Forward)
    ) {
        (
            "↑↓ 选择 · Enter 确认 · Esc 返回",
            "↑↓ 选择 · Enter 确认 · Esc",
        )
    } else if active == Some(ActiveOverlay::DeleteConfirm) {
        ("Enter / y 删除 · Esc / n 取消", "Enter/y 删除 · Esc/n 取消")
    } else if active == Some(ActiveOverlay::Preview) {
        if !crate::interaction::zoomable(app) {
            (
                "[ ] 切换 · Space 暂停/播放 · E 另存为 · Esc 返回",
                "[ ] 切换 · Space 播放 · Esc",
            )
        } else {
            (
                "[ ] 切换 · 滚轮缩放 · 拖动平移 · 0 复位 · o 外部打开 · Esc/q 返回",
                "[ ] 切换 · 滚轮缩放 · Esc/q",
            )
        }
    } else if app.auth.is_new_login() {
        (
            "Enter 确认重新登录 · F9 代理 · Esc 返回 · Ctrl+Q 退出",
            "Enter 确认 · Esc 返回",
        )
    } else if app.auth.is_recovering() {
        (
            "填入旧本地密钥 · Enter 恢复 · F5 重新登录 · F9 代理 · Esc 修改 API",
            "Enter 恢复 · F5 重新登录",
        )
    } else if app.auth.setup.is_some() {
        (
            "Tab 切换字段 · Enter 保存 · F9 代理 · F2 官网 · F1 帮助 · Ctrl+Q 退出",
            "Tab 切换 · Enter 保存 · F9 代理",
        )
    } else if app.auth.state != "authorizationStateReady" {
        (
            "Enter 继续 · F9 代理 · F3 修改 API · F4 设置 · Ctrl+Q 退出",
            "Enter 继续 · F9 代理 · Ctrl+Q 退出",
        )
    } else if !app.multi_select.is_empty() {
        (
            "Space / 点击勾选消息 · a 全选 · f 转发 · c 复制 · d 删除 · Esc 退出多选",
            "a 全选 · f 转发 · c 复制 · d 删除",
        )
    } else if matches!(app.input_mode, InputMode::React(_)) && app.composer_focus {
        (
            "1–8 快捷回应 · PgUp/PgDn 翻页 · Enter 提交表情 · Esc 取消",
            "1–8 回应 · Enter 提交 · Esc",
        )
    } else if app.input_mode == InputMode::Search && app.composer_focus {
        (
            "Ctrl+F 切换类型 · Enter 查找 · Tab 浏览结果 · Esc 返回",
            "Ctrl+F 类型 · Enter 查找 · Esc",
        )
    } else if app.keyboard().is_some_and(|k| k.focused) {
        (
            "方向键选择按钮 · Enter 发送 · F8 收起键盘 · Esc 返回",
            "↑↓ 选择 · Enter 发送 · F8 收起",
        )
    } else if let Some(popup) = app.composer_popup() {
        if matches!(popup.mode, teleaf_core::completion::PopupMode::InlineBot(_)) {
            (
                "↑↓ 选择行内结果 · Enter 发送 · Esc 关闭",
                "↑↓ 选择 · Enter 发送 · Esc",
            )
        } else {
            (
                "↑↓ 选择补全 · Tab / Enter 插入 · Esc 关闭",
                "↑↓ 选择 · Tab 插入 · Esc 关闭",
            )
        }
    } else if app.input_mode != InputMode::Off && app.composer_focus {
        (
            "Enter 提交 · Shift+Enter/Ctrl+J 换行 · Tab 保留草稿 · Markdown · Esc 返回",
            "Ctrl+J 换行 · Tab 保留草稿",
        )
    } else if app.focus_messages && app.selected_album().is_some() {
        (
            "h/l 或 ←→ 切图 · v/Enter 预览 · o 外部打开 · [ ] 分组 · ? 帮助",
            "h/l 切图 · v 预览 · o 外部打开",
        )
    } else if app.focus_messages
        && app
            .selected_message()
            .is_some_and(crate::store::Message::has_spoiler)
    {
        (
            "Space 显示/隐藏剧透 · Enter 操作 · r 回复 · ? 帮助",
            "Space 切换剧透 · Enter 操作",
        )
    } else if app.focus_messages {
        (
            "i 写消息 · r 回复 · Enter 操作 · / 搜索 · Ctrl+K 找会话 · [ ] 分组 · ? 帮助",
            "i 写消息 · r 回复 · / 搜索 · ? 帮助",
        )
    } else {
        (
            "↑↓ 选择 · Enter 打开 · Ctrl+K 找会话 · Tab 消息 · s 设置 · ? 帮助",
            "↑↓ 选择 · Enter 打开 · Ctrl+K",
        )
    };
    if text_width(wide) <= usize::from(width) {
        wide
    } else if app.focus_messages && wide.starts_with("i 写消息") && width >= 50 {
        "i 写消息 · r 回复 · Enter 操作 · / 搜索 · ? 帮助"
    } else {
        narrow
    }
}

pub(super) fn header(frame: &mut Frame, app: &mut App, area: Rect) {
    frame
        .buffer_mut()
        .set_style(area, Style::default().bg(palette().surface));
    let connection = if app.demo {
        "离线演示"
    } else if app.auth.is_recovering() {
        "恢复登录"
    } else if app.auth.setup.is_some() {
        "首次设置"
    } else if app.auth.state == "authorizationStateReady" {
        &app.connection_label
    } else if app.tdlib_connected {
        "登录 Telegram"
    } else if app.status.starts_with("正在") {
        "连接中"
    } else {
        "连接失败"
    };
    let ready = app.auth.state == "authorizationStateReady" && app.auth.setup.is_none();
    let back = !ready || (area.width < 78 && app.focus_messages && app.store.active_chat.is_some());
    let tools_width = if !ready {
        if area.width < 60 { 18 } else { 23 }
    } else if area.width < 60 {
        12
    } else {
        16
    };
    let brand_x = if ready && back { area.x + 6 } else { area.x };
    let mut header_spans = vec![
        Span::styled(
            " Teleaf ",
            Style::default()
                .fg(palette().accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if area.width < 60 {
                String::new()
            } else {
                format!("· {connection}")
            },
            palette().muted_style(),
        ),
    ];
    if let Some(call) = &app.calls.active_call {
        header_spans.push(Span::styled(
            format!(" · [通话:{}]", call.peer_name),
            Style::default()
                .fg(palette().accent)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if app.proxy.active_summary().is_some() && area.width >= 60 {
        header_spans.push(Span::styled(
            " · [代理]",
            Style::default()
                .fg(palette().accent)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if !app.mouse_enabled {
        header_spans.push(Span::styled(
            if area.width < 60 {
                " [鼠标关]"
            } else {
                " · [鼠标关 · F6]"
            },
            Style::default()
                .fg(palette().error)
                .add_modifier(Modifier::BOLD),
        ));
    }
    frame.render_widget(
        Paragraph::new(Line::from(header_spans)),
        Rect::new(
            brand_x,
            area.y,
            area.width.saturating_sub(tools_width + brand_x - area.x),
            1,
        ),
    );
    if ready && back {
        button(
            frame,
            app,
            Rect::new(area.x, area.y, 6, 1),
            "[返回]",
            Action::Back,
        );
    }
    let tools = Rect::new(
        area.right().saturating_sub(tools_width),
        area.y,
        tools_width,
        1,
    );
    let cols = Layout::horizontal([
        Constraint::Length(if ready {
            0
        } else if area.width < 60 {
            6
        } else {
            7
        }),
        Constraint::Length(if area.width < 60 { 6 } else { 8 }),
        Constraint::Min(1),
    ])
    .split(tools);
    if !ready && app.auth.can_go_back() {
        button(frame, app, cols[0], "[返回]", Action::Back);
    }
    button(frame, app, cols[1], "[设置]", Action::Settings);
    button(frame, app, cols[2], "[帮助]", Action::Help);
}
pub(super) fn footer(frame: &mut Frame, app: &mut App, area: Rect) {
    let hint = shortcut_hint(app, area.width);
    let notice = app.notice.as_deref().or(app.media.last_error.as_deref());
    let auth_footer_error = app.auth.is_error && app.auth.state == "authorizationStateReady";
    let media_footer_error = app.notice.is_none() && app.media.last_error.is_some();
    let notice_is_error = app
        .notice
        .as_deref()
        .is_some_and(|text| app.notice_error || is_error_notice(text));
    let footer = if auth_footer_error {
        app.auth.message.as_str()
    } else {
        notice.unwrap_or(hint)
    };
    let footer_style = Style::default()
        .fg(
            if auth_footer_error || media_footer_error || notice_is_error {
                palette().error
            } else if notice.is_some() {
                palette().text
            } else {
                palette().muted
            },
        )
        .bg(palette().surface);
    let footer_line = Line::raw(text::ellipsize(footer, usize::from(area.width)));
    draw_line(frame, area, &footer_line, footer_style);
}
pub(super) fn recovery_page(frame: &mut Frame, app: &mut App, area: Rect) {
    let fresh = app.auth.is_new_login();
    let compact = area.width < 50 || area.height < 18;
    let inner = dialog(frame, centered(area, 72, 18), app.auth.title());
    let rows = Layout::vertical([
        Constraint::Length(if compact { 2 } else { 5 }),
        Constraint::Length(if fresh { 0 } else { 3 }),
        Constraint::Min(1),
        Constraint::Length(2),
    ])
    .split(inner);
    let detail = match (fresh, compact) {
        (true, true) => "旧数据保留。重新验证手机号后同步云端聊天。",
        (true, false) => {
            "不知道旧密钥也可以继续。
将创建独立的登录目录，旧数据库和文件保留在原处。
API ID 和 Hash 沿用刚才的填写，无需重新领取。
接下来用手机号、验证码登录，云端聊天会重新同步。"
        }
        (false, true) => {
            "旧本地密钥：TG_DB_KEY
不知道密钥可重新登录。"
        }
        (false, false) => {
            "本机有旧登录数据，但没有保存对应的本地密钥。
这里填写旧版本 TG_DB_KEY 的值。
它不是 API Hash，也不是 Telegram 两步验证密码。
不知道密钥？点击下方“重新登录”即可保留旧数据继续。"
        }
    };
    frame.render_widget(Paragraph::new(detail).wrap(Wrap { trim: true }), rows[0]);
    if !fresh {
        auth_field(frame, app, rows[1], 2, "旧本地密钥（TG_DB_KEY）");
    }
    frame.render_widget(
        Paragraph::new(app.auth.message.clone())
            .wrap(Wrap { trim: true })
            .style(Style::default().fg(palette().error)),
        rows[2],
    );
    let buttons = if compact {
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).split(rows[3])
    } else {
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).split(rows[3])
    };
    button(
        frame,
        app,
        buttons[0],
        if fresh {
            "[返回]"
        } else {
            "[不知道密钥，重新登录]"
        },
        if fresh {
            Action::Back
        } else {
            Action::NewLogin
        },
    );
    button(
        frame,
        app,
        buttons[1],
        if fresh {
            "[确认重新登录]"
        } else {
            "[恢复登录]"
        },
        Action::Confirm,
    );
}

pub(super) fn auth_page(frame: &mut Frame, app: &mut App, area: Rect) {
    if app.auth.is_recovering() {
        recovery_page(frame, app, area);
        return;
    }
    if app.auth.setup.is_none()
        && let Some(link) = app.auth.confirmation_link.as_deref()
        && let Some(code) = crate::qr::rows(link)
    {
        let w = code[0].chars().count() as u16;
        let h = code.len() as u16;
        if w <= area.width && h < area.height {
            let rect = centered(area, w, h + 1);
            let style = Style::default()
                .fg(ratatui::style::Color::Rgb(0, 0, 0))
                .bg(ratatui::style::Color::Rgb(255, 255, 255));
            for (i, s) in code.into_iter().enumerate() {
                frame.render_widget(
                    Paragraph::new(s).style(style),
                    Rect::new(rect.x, rect.y + i as u16, w, 1),
                );
            }
            button(
                frame,
                app,
                Rect::new(rect.x, rect.y + h, w, 1),
                "[扫码登录 · F2 打开链接]",
                Action::OpenLink,
            );
            return;
        }
    }
    let compact = area.height < 22 || area.width < 50;
    let setup = app.auth.setup.is_some();
    let inner = dialog(
        frame,
        centered(
            area,
            66,
            if compact {
                16
            } else if setup {
                22
            } else {
                17
            },
        ),
        app.auth.title(),
    );
    let rows = Layout::vertical([
        Constraint::Length(if compact {
            2
        } else if setup {
            5
        } else {
            3
        }),
        Constraint::Length(3),
        Constraint::Length(if setup && !compact { 3 } else { 0 }),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let detail = if setup {
        if compact {
            "填写 API ID / Hash；Tab 切换
官网无法注册：F1 查看帮助"
        } else {
            "此安装包尚未提供项目 API 凭据，请填写一次。
1  打开官网，登录后进入 API development tools
2  创建应用，Platform 选择 Desktop
3  粘贴 API ID 和 API Hash，只需填写一次
官网无法注册：按 F1 查看帮助。"
        }
    } else {
        &app.auth.detail
    };
    frame.render_widget(
        Paragraph::new(detail.to_owned()).wrap(Wrap { trim: true }),
        rows[0],
    );
    if setup {
        let focused = app.auth.setup.as_ref().expect("form").focused;
        auth_field(
            frame,
            app,
            rows[1],
            if compact { focused } else { 0 },
            if compact && focused == 1 {
                "API Hash · 2/2"
            } else {
                "API ID · 1/2"
            },
        );
        if !compact {
            auth_field(frame, app, rows[2], 1, "API Hash · 2/2");
        }
    } else if let Some(label) = app.auth.input_label() {
        auth_field(frame, app, rows[1], 0, label);
    } else if let Some(link) = &app.auth.confirmation_link {
        frame.render_widget(
            Paragraph::new(link.to_owned())
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(palette().accent)),
            rows[1],
        );
        app.hit_targets
            .push((rows[1], Target::Command(Action::OpenLink)));
    }
    let connection_error = !app.tdlib_connected && !app.status.starts_with("正在") && !setup;
    let message = if connection_error {
        &app.status
    } else {
        &app.auth.message
    };
    frame.render_widget(
        Paragraph::new(message.to_owned())
            .style(
                Style::default().fg(if app.auth.is_error || connection_error {
                    palette().error
                } else {
                    palette().accent
                }),
            )
            .wrap(Wrap { trim: true }),
        rows[3],
    );
    let cols = Layout::horizontal([
        Constraint::Percentage(33),
        Constraint::Percentage(34),
        Constraint::Percentage(33),
    ])
    .split(rows[4]);
    if !setup && app.auth.state == "authorizationStateWaitPhoneNumber" {
        button(
            frame,
            app,
            Rect::new(rows[0].x, rows[0].bottom() - 1, rows[0].width, 1),
            "[二维码登录 · F5]",
            Action::QrLogin,
        );
    }
    button(
        frame,
        app,
        cols[0],
        if app.auth.confirmation_link.is_some() {
            "[打开 F2]"
        } else {
            "[官网]"
        },
        Action::OpenLink,
    );
    button(
        frame,
        app,
        cols[1],
        if setup { "[切换]" } else { "[API]" },
        if setup {
            Action::NextField
        } else {
            Action::ApiSetup
        },
    );
    if setup || app.auth.has_input() {
        button(frame, app, cols[2], "[继续]", Action::Confirm);
    }
}
