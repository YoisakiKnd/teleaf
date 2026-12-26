//! Sticker tabs and navigation. Pack bodies are fetched only when opened.
use crate::store::Sticker;
use crate::text::EditKey;
use crate::{CoreState, TdWorker, actions, send_request, text};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Recent,
    Favorites,
    Gifs,
    Set(i64),
    Search,
}
#[derive(Default)]
pub struct Panel {
    pub preview_request: Option<(String, i64, i64)>,
    pub tab: Tab,
    pub columns: usize,
    pub rows: usize,
    pub top: usize,
    pub query: String,
    pub query_cursor: usize,
    pub submitted: String,
    pub search_focus: bool,
    pub generation: u64,
    pub loading: bool,
    pub preview_visible: bool,
    pub requested_sets: std::collections::HashSet<i64>,
}
impl CoreState {
    pub fn sticker_pack(&self) -> Option<(i64, bool)> {
        match self.choice.as_ref()?.kind {
            crate::operations::Dialog::Pack { set, installed, .. } => Some((set, installed)),
            _ => None,
        }
    }
    pub(crate) fn sticker_grid_open(&self) -> bool {
        self.sticker_picker || self.sticker_pack().is_some()
    }
    pub fn sticker_items(&self) -> &[Sticker] {
        let tab = self
            .sticker_pack()
            .map_or(self.sticker_panel.tab, |(id, _)| Tab::Set(id));
        match tab {
            Tab::Recent => &self.store.recent_stickers,
            Tab::Favorites => &self.store.favorite_stickers,
            Tab::Gifs => &self.store.saved_animations,
            Tab::Set(id) => self
                .store
                .sticker_sets
                .iter()
                .find(|(key, _)| *key == id)
                .map(|(_, s)| s.as_slice())
                .unwrap_or(&[]),
            Tab::Search => &self.store.sticker_results,
        }
    }
    pub fn visible_sticker_animation(&self) -> Option<&crate::store::MediaFile> {
        let panel = &self.sticker_panel;
        let row = self.sticker_cursor / panel.columns.max(1);
        if !self.window_focused
            || !self.sticker_grid_open()
            || !panel.preview_visible
            || panel.search_focus
            || self.preview_message.is_some()
            || !(panel.top..panel.top.saturating_add(panel.rows)).contains(&row)
        {
            return None;
        }
        let preview = &self.sticker_items().get(self.sticker_cursor)?.preview;
        (preview.kind == crate::store::MediaKind::Animation).then_some(preview.detail.as_ref()?)
    }
    pub fn sticker_tabs(&self) -> Vec<(Tab, String)> {
        let mut tabs = vec![
            (Tab::Recent, "最近".into()),
            (Tab::Favorites, "收藏".into()),
            (Tab::Gifs, "GIF".into()),
        ];
        tabs.extend(
            self.store
                .installed_sticker_sets
                .iter()
                .map(|(id, title)| (Tab::Set(*id), title.clone())),
        );
        if self.sticker_panel.tab == Tab::Search {
            tabs.push((Tab::Search, "搜索结果".into()));
        }
        tabs
    }
}
pub fn open(app: &mut CoreState, worker: &TdWorker) {
    app.close_overlays();
    app.multi_select.clear();
    app.failed_files.clear();
    app.sticker_picker = true;
    app.focus_messages = true;
    app.sticker_cursor = 0;
    let generation = app.sticker_panel.generation;
    app.sticker_panel = Panel {
        generation,
        ..Panel::default()
    };
    send_request(app, worker, actions::recent_stickers());
    send_request(
        app,
        worker,
        json!({"@type":"getFavoriteStickers","@extra":"favorite-stickers"}),
    );
    send_request(app, worker, actions::saved_animations());
    send_request(
        app,
        worker,
        json!({"@type":"getInstalledStickerSets","sticker_type":{"@type":"stickerTypeRegular"},"@extra":"installed-sticker-sets"}),
    );
}
pub fn select_tab(app: &mut CoreState, worker: &TdWorker, tab: Tab) -> bool {
    app.sticker_panel.tab = tab;
    app.sticker_panel.search_focus = false;
    app.sticker_panel.top = 0;
    app.sticker_cursor = 0;
    if let Tab::Set(id) = tab {
        if let Some(index) = app
            .store
            .sticker_sets
            .iter()
            .position(|(key, _)| *key == id)
        {
            let entry = app.store.sticker_sets.remove(index).unwrap();
            app.store.sticker_sets.push_back(entry);
        } else if app.sticker_panel.requested_sets.insert(id)
            && !send_request(
                app,
                worker,
                json!({"@type":"getStickerSet","set_id":id.to_string(),"@extra":format!("sticker-set:{id}")}),
            )
        {
            app.sticker_panel.requested_sets.remove(&id);
        }
    }
    true
}
pub fn cycle_tab(app: &mut CoreState, worker: &TdWorker, delta: isize) -> bool {
    let tabs = app.sticker_tabs();
    let current = tabs
        .iter()
        .position(|(tab, _)| *tab == app.sticker_panel.tab)
        .unwrap_or(0);
    let next = current.saturating_add_signed(delta).min(tabs.len() - 1);
    select_tab(app, worker, tabs[next].0)
}
fn emoji_query(query: &str) -> bool {
    use unicode_properties::UnicodeEmoji;
    use unicode_segmentation::UnicodeSegmentation;
    !query.trim().is_empty()
        && query.graphemes(true).all(|g| {
            if g.chars().all(char::is_whitespace) {
                return true;
            }
            let mut chars = g.chars();
            let first = chars.next().unwrap();
            first.is_emoji_char()
                && (!first.is_ascii() || g.ends_with('\u{20e3}'))
                && chars.all(|c| c.is_emoji_char_or_emoji_component())
        })
}

#[test]
fn emoji_search_requires_real_emoji() {
    for s in ["あ", "한국", "。", "㐀", "𠀀", "😀猫", "123"] {
        assert!(!emoji_query(s));
    }
    assert!(emoji_query("👩‍💻 1️⃣ ❤️"));
}

pub fn search(app: &mut CoreState, worker: &TdWorker) {
    let query = app.sticker_panel.query.trim().to_owned();
    if query.is_empty() {
        select_tab(app, worker, Tab::Recent);
        return;
    }
    app.sticker_panel.generation += 1;
    app.sticker_panel.submitted = query.clone();
    app.store.sticker_search_tag = format!("sticker-search:{}", app.sticker_panel.generation);
    app.store.sticker_results.clear();
    app.sticker_panel.loading = true;
    select_tab(app, worker, Tab::Search);
    let emoji = emoji_query(&query);
    if !send_request(
        app,
        worker,
        json!({"@type":"searchStickers","sticker_type":{"@type":"stickerTypeRegular"},
        "emojis":if emoji { &query } else { "" },"query":if emoji { "" } else { &query },
        "input_language_codes":["zh-CN","en"],"offset":0,"limit":64,"@extra":app.store.sticker_search_tag}),
    ) {
        app.sticker_panel.loading = false;
    }
}
pub fn key(app: &mut CoreState, worker: &TdWorker, key: EditKey) {
    if key == EditKey::Esc {
        close(app);
        return;
    }
    if key == EditKey::Tab || key == EditKey::BackTab {
        app.sticker_panel.search_focus = !app.sticker_panel.search_focus;
        return;
    }
    if app.sticker_panel.search_focus {
        if key == EditKey::Enter {
            search(app, worker);
        } else if app.sticker_panel.query.len() < 256 || !matches!(key, EditKey::Char(_)) {
            text::edit(
                &mut app.sticker_panel.query,
                &mut app.sticker_panel.query_cursor,
                key,
            );
        }
        return;
    }
    let cols = app.sticker_panel.columns.max(1);
    let delta = match key {
        EditKey::Left | EditKey::Char('h') => -1,
        EditKey::Right | EditKey::Char('l') => 1,
        EditKey::Up | EditKey::Char('k') => -(cols as isize),
        EditKey::Down | EditKey::Char('j') => cols as isize,
        EditKey::PageUp => -((cols * app.sticker_panel.rows.max(1)) as isize),
        EditKey::PageDown => (cols * app.sticker_panel.rows.max(1)) as isize,
        EditKey::Char('[') => {
            cycle_tab(app, worker, -1);
            return;
        }
        EditKey::Char(']') => {
            cycle_tab(app, worker, 1);
            return;
        }
        EditKey::Char('f') => {
            favorite(app, worker);
            return;
        }
        EditKey::Char('/') => {
            app.sticker_panel.search_focus = true;
            return;
        }
        EditKey::Enter => {
            crate::interaction::perform(app, worker, crate::Action::Confirm);
            return;
        }
        _ => 0,
    };
    app.sticker_cursor = app
        .sticker_cursor
        .saturating_add_signed(delta)
        .min(app.sticker_items().len().saturating_sub(1));
}
pub fn download_visible(app: &mut CoreState, worker: &TdWorker) {
    if !app.sticker_grid_open() || !app.sticker_panel.preview_visible || !app.window_focused {
        return;
    }
    let start = app.sticker_panel.top * app.sticker_panel.columns.max(1);
    let count = app.sticker_panel.rows.max(1) * app.sticker_panel.columns.max(1);
    let mut ids: Vec<i32> = app
        .sticker_items()
        .iter()
        .skip(start)
        .take(count)
        .filter_map(|s| {
            let preview = &s.preview;
            if preview.file_id > 0 {
                return preview.path.is_none().then_some(preview.file_id);
            }
            // A few vector/video packs have no static poster. Only fetch
            // small built-in formats for the native grid, never arbitrary GIFs.
            let detail = preview.detail.as_ref()?;
            (app.sticker_pack().is_some()
                && detail.builtin_animation
                && detail.file_id > 0
                && detail.path.is_none()
                && (1..=1024 * 1024).contains(&detail.size))
            .then_some(detail.file_id)
        })
        .collect();
    // Outside the posterless pack fallback, only fetch the selected detail.
    if let Some(detail) = app.visible_sticker_animation()
        && detail.path.is_none()
        && detail.file_id > 0
        && detail.size <= crate::AUTO_ANIMATION_MAX_BYTES
        && app
            .video_backend
            .auto_download(detail.size, detail.builtin_animation)
        && !ids.contains(&detail.file_id)
    {
        ids.insert(0, detail.file_id);
    }
    for id in ids {
        if app.requested_files.len() >= 4 {
            break;
        }
        if app.failed_files.contains(&id) || !app.requested_files.insert(id) {
            continue;
        }
        if !send_request(app, worker, actions::download(id)) {
            app.requested_files.remove(&id);
            app.mark_file_failed(id);
        }
    }
}
pub fn preview_pack(app: &mut CoreState, worker: &TdWorker) {
    let Some(chat) = app.store.active_chat else {
        return;
    };
    let Some(set) = app
        .selected_message()
        .map(|m| m.info.extras().set_id)
        .filter(|id| *id != 0)
    else {
        return;
    };
    let tag = format!("preview-pack:{}", app.next_sync_generation());
    if send_request(
        app,
        worker,
        json!({"@type":"getStickerSet","set_id":set.to_string(),"@extra":tag}),
    ) {
        app.sticker_panel.preview_request = Some((tag, chat, set));
    }
}
pub fn pack_response(app: &mut CoreState, v: &Value) -> Option<(Option<Value>, bool)> {
    let extra = v["@extra"].as_str()?;
    if extra == "refresh-packs" && v["@type"] == "ok" {
        app.notice = Some("贴纸包已更新".into());
        return Some((
            Some(
                json!({"@type":"getInstalledStickerSets","sticker_type":{"@type":"stickerTypeRegular"},"@extra":"installed-sticker-sets"}),
            ),
            true,
        ));
    }
    extra.strip_prefix("preview-pack:")?;
    let Some((_, chat, set)) = app
        .sticker_panel
        .preview_request
        .take_if(|(tag, _, _)| tag == extra)
    else {
        return Some((None, false));
    };
    if Some(chat) != app.store.active_chat {
        return Some((None, false));
    }
    if v["@type"] != "stickerSet" || crate::store::integer(v.get("id")) != set {
        app.notice = Some("无法加载贴纸包".into());
        return Some((None, true));
    }
    // pack_response consumes this update before the normal store handler.
    // Keep real sticker files in the same bounded cache used by the picker,
    // so subsequent updateFile events also reach uninstalled sets.
    app.store.apply(v);
    let stickers = v["stickers"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let title: String = v["title"]
        .as_str()
        .unwrap_or("贴纸包")
        .chars()
        .take(96)
        .collect();
    let emojis = stickers
        .iter()
        .take(256)
        .map(|s| {
            s["emoji"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("□")
                .chars()
                .take(16)
                .collect()
        })
        .collect();
    app.prompt(
        crate::operations::Dialog::Pack {
            set,
            installed: v["is_installed"] == true,
            emojis,
        },
        format!("{} 张 · {title}", stickers.len()),
    );
    Some((None, true))
}
pub fn on_response(app: &mut CoreState, value: &Value) {
    let extra = value["@extra"].as_str().unwrap_or("");
    if extra == app.store.sticker_search_tag && !extra.is_empty() {
        app.sticker_panel.loading = false;
    }
    if let Some(id) = extra
        .strip_prefix("sticker-set:")
        .and_then(|id| id.parse().ok())
    {
        app.sticker_panel.requested_sets.remove(&id);
    }
    app.sticker_cursor = app
        .sticker_cursor
        .min(app.sticker_items().len().saturating_sub(1));
}

pub fn favorite(app: &mut CoreState, worker: &TdWorker) {
    if let Some(item) = app.sticker_items().get(app.sticker_cursor) {
        let id = item.file_id;
        if item.is_animation {
            send_request(app, worker, actions::remove_saved_animation(id));
            return;
        }
        let remove = app.store.favorite_stickers.iter().any(|s| s.file_id == id);
        let request = json!({"@type":if remove { "removeFavoriteSticker" } else { "addFavoriteSticker" },"sticker":{"@type":"inputFileId","id":id},"@extra":"refresh-favorites"});
        send_request(app, worker, request);
    }
}

pub fn close(app: &mut CoreState) {
    app.sticker_picker = false;
    app.preview_generation = app.preview_generation.wrapping_add(1);
    if app.store.active_chat.is_some() {
        if app.input_mode == crate::InputMode::Off {
            app.input_mode = crate::InputMode::Send;
        }
        app.focus_messages = true;
        app.composer_focus = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tdlib::{TdCommand, TdEvent};
    fn sticker(id: i32) -> Value {
        json!({"sticker":{"id":id,"local":{"is_downloading_completed":false}},"emoji":"😊","width":128,"height":128,"format":{"@type":"stickerFormatWebp"}})
    }
    #[test]
    fn pack_preview_downloads_only_visible_thumbnails_and_stops_on_close() {
        let mut app = crate::fixture();
        let (worker, rx) = TdWorker::test_pair();
        let chat = app.store.active_chat.unwrap();
        app.sticker_panel.preview_request = Some(("preview-pack:1".into(), chat, 55));
        let stickers = (1..=42)
            .map(|id| {
                json!({"emoji":"😊","format":{"@type":"stickerFormatTgs"},
            "sticker":{"id":100+id,"size":12345},"thumbnail":{"file":{"id":id}}})
            })
            .collect::<Vec<_>>();
        let response = json!({"@type":"stickerSet","id":"55","title":"Cats","@extra":"preview-pack:1","stickers":stickers});
        app.apply(TdEvent::Update(response));
        assert_eq!(app.sticker_pack(), Some((55, false)));
        assert_eq!(app.sticker_items().len(), 42);
        assert!(!app.sticker_picker);
        download_visible(&mut app, &worker);
        assert!(rx.try_recv().is_err());
        app.sticker_panel.preview_visible = true;
        app.sticker_panel.top = 8;
        app.sticker_panel.columns = 5;
        app.sticker_panel.rows = 1;
        download_visible(&mut app, &worker);
        for id in [41, 42] {
            let TdCommand::Request(req) = rx.try_recv().unwrap() else {
                panic!()
            };
            assert_eq!(req["@type"], "downloadFile");
            assert_eq!(req["file_id"], id);
        }
        assert!(rx.try_recv().is_err());
        app.apply(TdEvent::Update(json!({"@type":"updateFile","file":{"id":42,"local":{"path":"/cached/42.webp","is_downloading_completed":true}}})));
        assert_eq!(
            app.sticker_items()[41].preview.path.as_deref(),
            Some("/cached/42.webp")
        );
        let epoch = app.preview_generation;
        app.close_overlays();
        assert_ne!(epoch, app.preview_generation);
        app.sticker_panel.top = 0;
        download_visible(&mut app, &worker);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn packs_load_lazily_and_grid_downloads_only_visible_items() {
        let mut app = crate::fixture();
        let (worker, requests) = TdWorker::test_pair();
        open(&mut app, &worker);
        let opening: Vec<_> = requests
            .try_iter()
            .filter_map(|r| {
                if let TdCommand::Request(v) = r {
                    Some(v["@type"].as_str().unwrap().to_owned())
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            opening,
            vec![
                "getRecentStickers",
                "getFavoriteStickers",
                "getSavedAnimations",
                "getInstalledStickerSets"
            ]
        );
        app.store.apply(&json!({"@type":"stickerSets","@extra":"installed-sticker-sets","sets":[{"id":"9007199254740993","title":"完整包名"}]}));
        let id = 9007199254740993;
        select_tab(&mut app, &worker, Tab::Set(id));
        let TdCommand::Request(request) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(request["set_id"], id.to_string());
        app.apply(TdEvent::Update(json!({"@type":"stickerSet","@extra":format!("sticker-set:{id}"),"id":id.to_string(),"stickers":(1..=30).map(sticker).collect::<Vec<_>>() })));
        app.sticker_panel.columns = 3;
        app.sticker_panel.rows = 2;
        app.sticker_panel.top = 2;
        download_visible(&mut app, &worker);
        assert!(
            requests.try_recv().is_err(),
            "text-only tiny grid must not download thumbnails"
        );
        app.sticker_panel.preview_visible = true;
        download_visible(&mut app, &worker);
        let ids: Vec<_> = requests
            .try_iter()
            .filter_map(|r| {
                if let TdCommand::Request(v) = r {
                    v["file_id"].as_i64()
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(ids, vec![7, 8, 9, 10]);
        download_visible(&mut app, &worker);
        assert!(
            requests.try_recv().is_err(),
            "visible download concurrency must stay at four"
        );
        select_tab(&mut app, &worker, Tab::Set(id));
        assert!(
            requests.try_recv().is_err(),
            "cached pack should not fetch again"
        );
    }

    #[test]
    fn saved_gifs_tab_only_downloads_animation_detail_for_selected_tile() {
        let mut app = crate::fixture();
        let (worker, requests) = TdWorker::test_pair();
        open(&mut app, &worker);
        while requests.try_recv().is_ok() {}
        app.apply(TdEvent::Update(json!({
            "@type": "animations",
            "@extra": "saved-animations",
            "animations": [
                {
                    "width": 160,
                    "height": 120,
                    "duration": 2,
                    "mime_type": "image/gif",
                    "thumbnail": {"format": {"@type": "thumbnailFormatJpeg"}, "file": {"id": 501, "local": {"is_downloading_completed": true, "path": "/t1.jpg"}}},
                    "animation": {"id": 601, "size": 10000, "local": {"is_downloading_completed": false}}
                },
                {
                    "width": 160,
                    "height": 120,
                    "duration": 2,
                    "mime_type": "image/gif",
                    "thumbnail": {"format": {"@type": "thumbnailFormatJpeg"}, "file": {"id": 502, "local": {"is_downloading_completed": true, "path": "/t2.jpg"}}},
                    "animation": {"id": 602, "size": 10000, "local": {"is_downloading_completed": false}}
                }
            ]
        })));
        select_tab(&mut app, &worker, Tab::Gifs);
        app.sticker_panel.columns = 3;
        app.sticker_panel.rows = 2;
        app.sticker_panel.preview_visible = true;
        app.sticker_cursor = 1;
        download_visible(&mut app, &worker);
        let ids: Vec<_> = requests
            .try_iter()
            .filter_map(|r| match r {
                TdCommand::Request(v) if v["@type"] == "downloadFile" => v["file_id"].as_i64(),
                _ => None,
            })
            .collect();
        assert_eq!(
            ids,
            vec![602],
            "only the selected GIF detail should download"
        );
        app.apply(TdEvent::Update(json!({
            "@type": "updateFile",
            "file": {"id": 602, "local": {"is_downloading_completed": true, "path": "/gif2.gif"}}
        })));
        assert_eq!(
            app.store.saved_animations[1].preview.detail_file(),
            (602, Some("/gif2.gif"))
        );
    }
    #[test]
    fn stale_search_responses_do_not_replace_new_results_and_grid_keys_use_columns() {
        let mut app = crate::fixture();
        let (worker, _) = TdWorker::test_pair();
        app.sticker_picker = true;
        app.sticker_panel.query = "猫".into();
        search(&mut app, &worker);
        let old = app.store.sticker_search_tag.clone();
        app.sticker_panel.query = "狗".into();
        search(&mut app, &worker);
        let current = app.store.sticker_search_tag.clone();
        app.apply(TdEvent::Update(json!({"@type":"stickers","@extra":current,"stickers":(1..=12).map(sticker).collect::<Vec<_>>() })));
        app.apply(TdEvent::Update(
            json!({"@type":"stickers","@extra":old,"stickers":[sticker(999)]}),
        ));
        assert_eq!(app.sticker_items().len(), 12);
        app.sticker_panel.columns = 3;
        key(&mut app, &worker, EditKey::Down);
        assert_eq!(app.sticker_cursor, 3);
        key(&mut app, &worker, EditKey::Right);
        assert_eq!(app.sticker_cursor, 4);
        key(&mut app, &worker, EditKey::Up);
        assert_eq!(app.sticker_cursor, 1);
        for id in 1..=6 {
            app.store
                .apply(&json!({"@type":"stickerSet","id":id,"stickers":[sticker(id)]}));
        }
        assert_eq!(app.store.sticker_sets.len(), 4);
    }
}
