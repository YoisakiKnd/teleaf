//! TDLib requests used by the interactive client.

use serde_json::{Value, json};

pub enum PushDeviceToken {
    Apns {
        device_token: String,
        is_sandbox: bool,
    },
    Fcm {
        token: String,
    },
}

impl std::fmt::Debug for PushDeviceToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Apns { .. } => "Apns([redacted])",
            Self::Fcm { .. } => "Fcm([redacted])",
        })
    }
}

/// Single-account registration. No token or payload in correlation IDs or errors.
pub fn register_device(token: &PushDeviceToken) -> Result<Value, &'static str> {
    let device_token = match token {
        PushDeviceToken::Apns {
            device_token,
            is_sandbox,
        } if !device_token.trim().is_empty() => {
            json!({"@type":"deviceTokenApplePush", "device_token":device_token, "is_app_sandbox":is_sandbox})
        }
        PushDeviceToken::Fcm { token } if !token.trim().is_empty() => {
            json!({"@type":"deviceTokenFirebaseCloudMessaging", "token":token, "encrypt":true})
        }
        _ => return Err("推送设备令牌不能为空"),
    };
    Ok(json!({"@type":"registerDevice", "device_token":device_token, "other_user_ids":[]}))
}

pub fn process_push_notification(payload: &str) -> Result<Value, &'static str> {
    if payload.trim().is_empty() {
        return Err("推送内容不能为空");
    }
    Ok(json!({"@type":"processPushNotification", "payload":payload}))
}

#[cfg(test)]
mod push_tests {
    use super::*;

    #[test]
    fn registers_apns_and_encrypted_fcm_for_one_account() {
        for is_sandbox in [true, false] {
            let apns = PushDeviceToken::Apns {
                device_token: "fixture".into(),
                is_sandbox,
            };
            assert_eq!(
                register_device(&apns).unwrap(),
                json!({
                    "@type":"registerDevice", "device_token":{
                        "@type":"deviceTokenApplePush", "device_token":"fixture", "is_app_sandbox":is_sandbox
                    }, "other_user_ids":[]
                })
            );
            assert!(!format!("{apns:?}").contains("fixture"));
        }
        let fcm = PushDeviceToken::Fcm {
            token: "fixture".into(),
        };
        assert_eq!(
            register_device(&fcm).unwrap(),
            json!({
                "@type":"registerDevice", "device_token":{
                    "@type":"deviceTokenFirebaseCloudMessaging", "token":"fixture", "encrypt":true
                }, "other_user_ids":[]
            })
        );
        assert!(!format!("{fcm:?}").contains("fixture"));
    }

    #[test]
    fn forwards_opaque_push_and_rejects_blank_inputs() {
        let payload = r#" {"data":"fixture"} "#;
        assert_eq!(
            process_push_notification(payload).unwrap(),
            json!({"@type":"processPushNotification", "payload":payload})
        );
        for blank in ["", "  \n"] {
            assert!(process_push_notification(blank).is_err());
            assert!(
                register_device(&PushDeviceToken::Apns {
                    device_token: blank.into(),
                    is_sandbox: false
                })
                .is_err()
            );
            assert!(
                register_device(&PushDeviceToken::Fcm {
                    token: blank.into()
                })
                .is_err()
            );
        }
    }
}

pub fn load_chats() -> Value {
    load_chat_list(crate::store::ChatList::Main)
}

pub fn load_chat_list(list: crate::store::ChatList) -> Value {
    let chat_list = list.json();
    json!({"@type":"loadChats","chat_list":chat_list,"limit":100,"@extra":format!("load-chats:{chat_list}")})
}

pub fn history(chat_id: i64, from_message_id: i64) -> Value {
    json!({
        "@type": "getChatHistory", "chat_id": chat_id,
        "from_message_id": from_message_id, "offset": 0, "limit": 50,
        "only_local": false, "@extra": format!("history:{chat_id}")
    })
}

fn text_content(text: Value) -> Value {
    json!({
        "@type": "inputMessageText",
        "text": text,
        "link_preview_options": null,
        "clear_draft": true
    })
}

pub fn send_text(chat_id: i64, text: String, reply_to: Option<i64>, quote: Option<&str>) -> Value {
    let quote=quote.map(|s|json!({"@type":"inputTextQuote","text":{"@type":"formattedText","text":s.chars().take(256).collect::<String>(),"entities":[]},"position":0}));
    let reply_to = reply_to.map(|message_id| {
        json!({"@type": "inputMessageReplyToMessage", "message_id": message_id,
            "quote": quote, "checklist_task_id": 0})
    });
    json!({
        "@type": "sendMessage", "chat_id": chat_id, "topic_id": null,
        "reply_to": reply_to, "options": null, "reply_markup": null,
        "input_message_content": text_content(crate::markdown::formatted_text(&text))
    })
}

pub fn edit_text(chat_id: i64, message_id: i64, text: String) -> Value {
    json!({
        "@type": "editMessageText", "chat_id": chat_id, "message_id": message_id,
        "reply_markup": null, "input_message_content": text_content(crate::markdown::formatted_text(&text))
    })
}

pub fn send_photo(chat_id: i64, path: &str, width: u32, height: u32) -> Value {
    json!({
        "@type": "sendMessage", "chat_id": chat_id, "topic_id": null,
        "reply_to": null, "options": null, "reply_markup": null,
        "input_message_content": {
            "@type": "inputMessagePhoto",
            "photo": {"@type": "inputFileLocal", "path": path},
            "thumbnail": null, "added_sticker_file_ids": [],
            "width": width, "height": height, "caption": null,
            "show_caption_above_media": false, "self_destruct_type": null,
            "has_spoiler": false
        }
    })
}

pub fn send_file(chat_id: i64, path: &str) -> Value {
    json!({
        "@type": "sendMessage", "chat_id": chat_id, "topic_id": null,
        "reply_to": null, "options": null, "reply_markup": null,
        "input_message_content": {
            "@type": "inputMessageDocument",
            "document": {"@type": "inputFileLocal", "path": path},
            "thumbnail": null, "disable_content_type_detection": true,
            "caption": null
        }
    })
}

pub fn delete_many(chat_id: i64, message_ids: Vec<i64>, for_everyone: bool) -> Value {
    json!({
        "@type": "deleteMessages", "chat_id": chat_id,
        "message_ids": message_ids, "revoke": for_everyone
    })
}

pub fn forward(from_chat_id: i64, message_id: i64, target_chat_id: i64) -> Value {
    forward_many(from_chat_id, vec![message_id], target_chat_id)
}

pub fn forward_many(from_chat_id: i64, message_ids: Vec<i64>, target_chat_id: i64) -> Value {
    forward_many_with_options(from_chat_id, message_ids, target_chat_id, false, false)
}
pub fn forward_many_with_options(
    from_chat_id: i64,
    message_ids: Vec<i64>,
    target_chat_id: i64,
    send_copy: bool,
    remove_caption: bool,
) -> Value {
    json!({
        "@type": "forwardMessages", "chat_id": target_chat_id,
        "topic_id": null, "from_chat_id": from_chat_id,
        "message_ids": message_ids, "options": null,
        "send_copy": send_copy || remove_caption, "remove_caption": remove_caption
    })
}

pub fn edit_caption(chat_id: i64, message_id: i64, text: &str, above: bool) -> Value {
    json!({"@type":"editMessageCaption","chat_id":chat_id,"message_id":message_id,"caption":crate::markdown::formatted_text(text),"show_caption_above_media":above,"reply_markup":null})
}
pub fn pin_message(chat_id: i64, message_id: i64, disable_notification: bool) -> Value {
    json!({"@type":"pinChatMessage","chat_id":chat_id,"message_id":message_id,"disable_notification":disable_notification,"only_for_self":false})
}
pub fn unpin_message(chat_id: i64, message_id: i64) -> Value {
    json!({"@type":"unpinChatMessage","chat_id":chat_id,"message_id":message_id})
}
pub fn get_message_link(chat_id: i64, message_id: i64) -> Value {
    json!({"@type":"getMessageLink","chat_id":chat_id,"message_id":message_id,"media_timestamp":0,"for_album":false,"in_message_thread":false,"@extra":"copy-message-link"})
}
pub fn set_poll_answer(chat: i64, message: i64, ids: Vec<usize>) -> Value {
    json!({"@type":"setPollAnswer","chat_id":chat,"message_id":message,"option_ids":ids})
}
pub fn stop_poll(chat: i64, message: i64) -> Value {
    json!({"@type":"stopPoll","chat_id":chat,"message_id":message,"reply_markup":null})
}
pub fn archive(chat: i64, archive: bool) -> Value {
    json!({"@type":"addChatToList","chat_id":chat,"chat_list":{"@type":if archive{"chatListArchive"}else{"chatListMain"}}})
}
pub fn mark_unread(chat: i64, marked: bool) -> Value {
    json!({"@type":"toggleChatIsMarkedAsUnread","chat_id":chat,"is_marked_as_unread":marked})
}
pub fn leave_chat(chat: i64) -> Value {
    json!({"@type":"leaveChat","chat_id":chat})
}
pub fn join_chat(chat: i64) -> Value {
    json!({"@type":"joinChat","chat_id":chat})
}
pub fn get_internal_link_type(link: &str) -> Value {
    json!({"@type":"getInternalLinkType","link":link})
}
pub fn check_chat_invite_link(link: &str) -> Value {
    json!({"@type":"checkChatInviteLink","invite_link":link})
}
pub fn join_chat_by_invite_link(link: &str) -> Value {
    json!({"@type":"joinChatByInviteLink","invite_link":link})
}
pub fn block_user(user: i64, block: bool) -> Value {
    json!({"@type":"setMessageSenderBlockList","sender_id":{"@type":"messageSenderUser","user_id":user},"block_list":block.then(||json!({"@type":"blockListMain"}))})
}
pub fn react(chat_id: i64, message_id: i64, emoji: String) -> Value {
    json!({
        "@type": "addMessageReaction", "chat_id": chat_id,
        "message_id": message_id,
        "reaction_type": {"@type": "reactionTypeEmoji", "emoji": emoji},
        "is_big": false, "update_recent_reactions": true
    })
}

pub fn remove_reaction(chat_id: i64, message_id: i64, emoji: String) -> Value {
    json!({
        "@type": "removeMessageReaction", "chat_id": chat_id,
        "message_id": message_id,
        "reaction_type": {"@type": "reactionTypeEmoji", "emoji": emoji}
    })
}

pub fn toggle_chat_mute(chat_id: i64, mute: bool) -> Value {
    json!({
        "@type": "setChatNotificationSettings",
        "chat_id": chat_id,
        "notification_settings": {
            "@type": "chatNotificationSettings",
            "use_default_mute_for": false,
            "mute_for": if mute { i32::MAX } else { 0 },
            "use_default_sound": true,
            "use_default_show_preview": true,
            "use_default_mute_stories": true,
            "use_default_story_sound": true,
            "use_default_show_story_sender": true,
            "use_default_disable_pinned_message_notifications": true,
            "use_default_disable_mention_notifications": true
        },
        "@extra": format!("mute:{chat_id}")
    })
}

pub fn toggle_chat_pin(list: crate::store::ChatList, chat_id: i64, pinned: bool) -> Value {
    json!({
        "@type": "toggleChatIsPinned",
        "chat_list": list.json(),
        "chat_id": chat_id,
        "is_pinned": pinned,
        "@extra": format!("pin:{chat_id}")
    })
}

pub fn jump_to_message(chat_id: i64, message_id: i64) -> Value {
    json!({
        "@type": "getChatHistory",
        "chat_id": chat_id,
        "from_message_id": message_id,
        "offset": -20,
        "limit": 50,
        "only_local": false,
        "@extra": format!("jump:{chat_id}:{message_id}")
    })
}

pub fn search_chats(query: String) -> Value {
    json!({
        "@type": "searchChats",
        "query": query,
        "limit": 32,
        "@extra": "quick-switch"
    })
}

pub fn get_chat_message_by_date(chat_id: i64, unix_date: i32) -> Value {
    json!({"@type":"getChatMessageByDate","chat_id":chat_id,"date":unix_date,"@extra":format!("date:{chat_id}")})
}
pub fn search(chat_id: i64, query: String) -> Value {
    json!({
        "@type": "searchChatMessages", "chat_id": chat_id,
        "topic_id": null, "query": query, "sender_id": null,
        "from_message_id": 0, "offset": 0, "limit": 50, "filter": null,
        "@extra": format!("search:{chat_id}")
    })
}

pub fn download(file_id: i32) -> Value {
    json!({
        "@type": "downloadFile", "file_id": file_id,
        "priority": 16, "offset": 0, "limit": 0, "synchronous": false,
        "@extra": format!("download:{file_id}")
    })
}

pub fn resend(chat_id: i64, message_id: i64) -> Value {
    json!({"@type":"resendMessages", "chat_id":chat_id,
        "message_ids":[message_id], "paid_message_star_count":0,
        "@extra":format!("resend:{chat_id}:{message_id}")})
}

pub fn recent_stickers() -> Value {
    json!({"@type": "getRecentStickers", "is_attached": false,
        "@extra": "recent-stickers"})
}

pub fn saved_animations() -> Value {
    json!({"@type": "getSavedAnimations", "@extra": "saved-animations"})
}

pub fn add_saved_animation(file_id: i32) -> Value {
    json!({"@type":"addSavedAnimation","animation":{"@type":"inputFileId","id":file_id},"@extra":"refresh-saved-animations"})
}
pub fn remove_saved_animation(file_id: i32) -> Value {
    json!({
        "@type": "removeSavedAnimation",
        "animation": {"@type": "inputFileId", "id": file_id},
        "@extra": "refresh-saved-animations"
    })
}

pub fn send_sticker(chat_id: i64, file_id: i32, emoji: &str, width: i32, height: i32) -> Value {
    json!({
        "@type": "sendMessage", "chat_id": chat_id, "topic_id": null,
        "reply_to": null, "options": null, "reply_markup": null,
        "input_message_content": {
            "@type": "inputMessageSticker",
            "sticker": {"@type": "inputFileId", "id": file_id},
            "thumbnail": null, "width": width, "height": height, "emoji": emoji
        }
    })
}

pub fn send_animation(chat_id: i64, file_id: i32, width: i32, height: i32, duration: i32) -> Value {
    json!({
        "@type": "sendMessage", "chat_id": chat_id, "topic_id": null,
        "reply_to": null, "options": null, "reply_markup": null,
        "input_message_content": {
            "@type": "inputMessageAnimation",
            "animation": {"@type": "inputFileId", "id": file_id},
            "thumbnail": null,
            "added_sticker_file_ids": [],
            "duration": duration,
            "width": width,
            "height": height,
            "caption": null,
            "show_caption_above_media": false,
            "has_spoiler": false
        }
    })
}

pub fn open_message_content(chat_id: i64, message_id: i64) -> Value {
    json!({"@type":"openMessageContent", "chat_id":chat_id, "message_id":message_id})
}

pub fn view_messages(
    chat_id: i64,
    ids: Vec<i64>,
    scope: Option<crate::store::MessageScope>,
) -> Value {
    use crate::store::MessageScope;
    let source = match scope {
        Some(MessageScope::Forum(_)) => "messageSourceForumTopicHistory",
        Some(MessageScope::Discussion(_)) => "messageSourceMessageThreadHistory",
        None => "messageSourceChatHistory",
    };
    json!({
        "@type": "viewMessages", "chat_id": chat_id,
        "message_ids": ids, "source": {"@type":source}, "force_read": false
    })
}

pub fn set_draft(chat_id: i64, text: &str, reply_to: Option<i64>) -> Value {
    let draft = (!text.is_empty() || reply_to.is_some()).then(|| {
        let mut content = text_content(crate::markdown::formatted_text(text));
        content["clear_draft"] = json!(false);
        json!({
            "@type":"draftMessage",
            "reply_to":reply_to.map(|message_id| json!({
                "@type":"inputMessageReplyToMessage", "message_id":message_id
            })),
            "input_message_text":content
        })
    });
    json!({"@type":"setChatDraftMessage","chat_id":chat_id,"topic_id":null,
        "draft_message":draft,"@extra":format!("draft:{chat_id}")})
}

pub fn get_instant_view(url: &str) -> Value {
    json!({"@type":"getWebPageInstantView","url":url,"only_local":false,"@extra":"instant-view"})
}

pub fn get_proxies() -> Value {
    json!({"@type": "getProxies", "@extra": "proxy-list"})
}

pub fn save_proxy(parsed: &crate::proxy::ParsedProxy, existing: Option<i32>) -> Value {
    let mut request = json!({
        "@type": if existing.is_some() { "editProxy" } else { "addProxy" },
        "proxy": {
            "@type": "proxy",
            "server": parsed.server,
            "port": parsed.port,
            "type": crate::proxy::proxy_type_json(parsed)
        },
        "enable": true
    });
    if let Some(id) = existing {
        request["proxy_id"] = json!(id);
    }
    request
}

pub fn enable_proxy(proxy_id: i32) -> Value {
    json!({"@type": "enableProxy", "proxy_id": proxy_id, "@extra": format!("proxy-toggle:{proxy_id}:1")})
}

pub fn disable_proxy() -> Value {
    json!({"@type": "disableProxy", "@extra": "proxy-toggle:0:0"})
}

pub fn remove_proxy(proxy_id: i32) -> Value {
    json!({"@type": "removeProxy", "proxy_id": proxy_id, "@extra": format!("proxy-remove:{proxy_id}")})
}

pub fn ping_proxy(proxy_id: i32) -> Value {
    json!({"@type": "pingProxy", "proxy_id": proxy_id, "@extra": format!("proxy-ping:{proxy_id}")})
}

pub fn search_public_chat(username: &str) -> Value {
    json!({
        "@type": "searchPublicChat",
        "username": username.trim_start_matches('@'),
        "@extra": format!("mention:{}", username.trim_start_matches('@'))
    })
}

pub fn callback_query(chat_id: i64, message_id: i64, data_base64: &str) -> Value {
    json!({
        "@type": "getCallbackQueryAnswer",
        "chat_id": chat_id,
        "message_id": message_id,
        "payload": {
            "@type": "callbackQueryPayloadData",
            "data": data_base64
        },
        "@extra": format!("callback:{chat_id}:{message_id}")
    })
}

pub fn get_forum_topics(chat_id: i64) -> Value {
    json!({
        "@type": "getForumTopics",
        "chat_id": chat_id,
        "query": "",
        "offset_date": 0,
        "offset_message_id": 0,
        "offset_forum_topic_id": 0,
        "limit": 64,
        "@extra": format!("topics:{chat_id}")
    })
}

pub fn get_message_thread(chat_id: i64, message_id: i64) -> Value {
    json!({
        "@type": "getMessageThread",
        "chat_id": chat_id,
        "message_id": message_id,
        "@extra": format!("thread-info:{chat_id}:{message_id}")
    })
}

pub fn get_message_thread_history(chat_id: i64, message_id: i64, from_message_id: i64) -> Value {
    json!({
        "@type": "getMessageThreadHistory",
        "chat_id": chat_id,
        "message_id": message_id,
        "from_message_id": from_message_id,
        "offset": 0,
        "limit": 50,
        "@extra": format!("thread-history:{chat_id}:{message_id}")
    })
}

pub fn scoped_history(chat: i64, scope: crate::store::MessageScope, from: i64) -> Value {
    match scope {
        crate::store::MessageScope::Forum(id) => json!({
            "@type":"getForumTopicHistory","chat_id":chat,"forum_topic_id":id,
            "from_message_id":from,"offset":0,"limit":50,
            "@extra":format!("thread-history:{chat}:{id}")
        }),
        crate::store::MessageScope::Discussion(id) => get_message_thread_history(chat, id, from),
    }
}

pub fn read_all_chat_mentions(chat_id: i64) -> Value {
    json!({"@type":"readAllChatMentions", "chat_id":chat_id})
}

pub fn search_chat_members(chat_id: i64, query: &str, limit: usize) -> Value {
    json!({
        "@type": "searchChatMembers",
        "chat_id": chat_id,
        "query": query,
        "limit": limit.clamp(1, 32),
        "filter": {"@type": "chatMembersFilterMembers"}
    })
}

pub fn get_inline_query_results(
    bot_user_id: i64,
    chat_id: i64,
    query: &str,
    offset: &str,
) -> Value {
    json!({
        "@type": "getInlineQueryResults",
        "bot_user_id": bot_user_id,
        "chat_id": chat_id,
        "user_location": null,
        "query": query,
        "offset": offset
    })
}

pub fn send_inline_query_result_message(
    chat_id: i64,
    query_id: i64,
    result_id: &str,
    reply_to: Option<i64>,
) -> Value {
    let reply_to = reply_to.map(|message_id| {
        json!({"@type": "inputMessageReplyToMessage", "message_id": message_id, "quote": null, "checklist_task_id": 0})
    });
    json!({
        "@type": "sendInlineQueryResultMessage",
        "chat_id": chat_id,
        "topic_id": null,
        "reply_to": reply_to,
        "options": null,
        "query_id": query_id.to_string(),
        "result_id": result_id,
        "hide_via_bot": false
    })
}

pub fn send_contact(
    chat_id: i64,
    phone_number: &str,
    first_name: &str,
    last_name: &str,
    user_id: i64,
) -> Value {
    json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "topic_id": null,
        "reply_to": null,
        "options": null,
        "reply_markup": null,
        "input_message_content": {
            "@type": "inputMessageContact",
            "contact": {
                "@type": "contact",
                "phone_number": phone_number,
                "first_name": first_name,
                "last_name": last_name,
                "vcard": "",
                "user_id": user_id
            }
        }
    })
}

pub fn open_web_app(chat_id: i64, bot_user_id: i64, url: &str) -> Value {
    json!({
        "@type": "openWebApp",
        "chat_id": chat_id,
        "bot_user_id": bot_user_id,
        "url": url,
        "parameters": {
            "@type": "webAppOpenParameters",
            "theme": {"@type": "themeParameters"},
            "application_name": "teleaf",
            "mode": {"@type": "webAppOpenModeFullSize"}
        }
    })
}

pub fn get_web_app_link_url(chat_id: i64, bot_user_id: i64, web_app_short_name: &str) -> Value {
    json!({
        "@type": "getWebAppLinkUrl",
        "chat_id": chat_id,
        "bot_user_id": bot_user_id,
        "web_app_short_name": web_app_short_name,
        "start_parameter": "",
        "parameters": {
            "@type": "webAppOpenParameters",
            "theme": {"@type": "themeParameters"},
            "application_name": "teleaf",
            "mode": {"@type": "webAppOpenModeFullSize"}
        },
        "allow_write_access": true
    })
}

pub fn send_poll(
    chat_id: i64,
    question: &str,
    options: &[String],
    is_anonymous: bool,
    allows_multiple_answers: bool,
    quiz_correct_index: Option<usize>,
    explanation: &str,
) -> Value {
    let poll_type = if let Some(correct) = quiz_correct_index {
        json!({
            "@type": "pollTypeQuiz",
            "correct_option_id": correct,
            "explanation": crate::markdown::formatted_text(explanation)
        })
    } else {
        json!({
            "@type": "pollTypeRegular",
            "allow_multiple_answers": allows_multiple_answers
        })
    };
    let opts: Vec<Value> = options
        .iter()
        .take(10)
        .map(|o| json!({"@type": "formattedText", "text": o, "entities": []}))
        .collect();
    json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "topic_id": null,
        "reply_to": null,
        "options": null,
        "reply_markup": null,
        "input_message_content": {
            "@type": "inputMessagePoll",
            "question": {"@type": "formattedText", "text": question, "entities": []},
            "options": opts,
            "is_anonymous": is_anonymous,
            "type": poll_type,
            "open_period": 0,
            "close_date": 0,
            "is_closed": false
        }
    })
}

pub fn set_name(first_name: &str, last_name: &str) -> Value {
    json!({"@type": "setName", "first_name": first_name, "last_name": last_name})
}

pub fn set_bio(bio: &str) -> Value {
    json!({"@type": "setBio", "bio": bio})
}

pub fn set_username(username: &str) -> Value {
    json!({"@type": "setUsername", "username": username})
}

pub fn set_profile_photo(path: &str) -> Value {
    json!({
        "@type": "setProfilePhoto",
        "photo": {
            "@type": "inputChatPhotoStatic",
            "photo": {"@type": "inputFileLocal", "path": path}
        },
        "is_public": true
    })
}

pub fn delete_profile_photo(profile_photo_id: i64) -> Value {
    json!({"@type": "deleteProfilePhoto", "profile_photo_id": profile_photo_id.to_string()})
}

pub fn import_contacts(phone_number: &str, first_name: &str, last_name: &str) -> Value {
    json!({
        "@type": "importContacts",
        "contacts": [{
            "@type": "contact",
            "phone_number": phone_number,
            "first_name": first_name,
            "last_name": last_name,
            "vcard": "",
            "user_id": 0
        }]
    })
}

pub fn remove_contacts(user_ids: Vec<i64>) -> Value {
    json!({"@type": "removeContacts", "user_ids": user_ids})
}

pub fn create_new_basic_group_chat(user_ids: Vec<i64>, title: &str) -> Value {
    json!({
        "@type": "createNewBasicGroupChat",
        "user_ids": user_ids,
        "title": title,
        "message_auto_delete_time": 0
    })
}

pub fn create_new_supergroup_chat(
    title: &str,
    is_forum: bool,
    is_channel: bool,
    description: &str,
) -> Value {
    json!({
        "@type": "createNewSupergroupChat",
        "title": title,
        "is_forum": is_forum,
        "is_channel": is_channel,
        "description": description,
        "location": null,
        "message_auto_delete_time": 0,
        "for_import": false
    })
}

pub fn create_forum_topic(chat_id: i64, name: &str) -> Value {
    json!({
        "@type": "createForumTopic",
        "chat_id": chat_id,
        "name": name,
        "icon": null
    })
}

pub fn edit_forum_topic(chat_id: i64, forum_topic_id: i64, name: &str) -> Value {
    json!({
        "@type": "editForumTopic",
        "chat_id": chat_id,
        "forum_topic_id": forum_topic_id,
        "name": name,
        "edit_icon_custom_emoji": false,
        "icon_custom_emoji_id": "0"
    })
}

pub fn toggle_forum_topic_closed(chat_id: i64, forum_topic_id: i64, is_closed: bool) -> Value {
    json!({
        "@type": "toggleForumTopicIsClosed",
        "chat_id": chat_id,
        "forum_topic_id": forum_topic_id,
        "is_closed": is_closed
    })
}

pub fn get_supergroup_members(supergroup_id: i64, offset: i32, limit: usize) -> Value {
    json!({
        "@type": "getSupergroupMembers",
        "supergroup_id": supergroup_id,
        "filter": {"@type": "supergroupMembersFilterRecent"},
        "offset": offset.max(0),
        "limit": limit.clamp(1, 64)
    })
}

pub fn set_chat_member_status(chat_id: i64, user_id: i64, status: Value) -> Value {
    json!({
        "@type": "setChatMemberStatus",
        "chat_id": chat_id,
        "member_id": {"@type": "messageSenderUser", "user_id": user_id},
        "status": status
    })
}

pub fn set_chat_title(chat_id: i64, title: &str) -> Value {
    json!({"@type": "setChatTitle", "chat_id": chat_id, "title": title})
}

pub fn set_chat_description(chat_id: i64, description: &str) -> Value {
    json!({"@type": "setChatDescription", "chat_id": chat_id, "description": description})
}

pub fn set_chat_photo(chat_id: i64, path: &str) -> Value {
    json!({
        "@type": "setChatPhoto",
        "chat_id": chat_id,
        "photo": {
            "@type": "inputChatPhotoStatic",
            "photo": {"@type": "inputFileLocal", "path": path}
        }
    })
}

pub fn get_chat_invite_links(chat_id: i64, creator_user_id: i64, limit: usize) -> Value {
    json!({
        "@type": "getChatInviteLinks",
        "chat_id": chat_id,
        "creator_user_id": creator_user_id,
        "is_revoked": false,
        "offset_date": 0,
        "offset_invite_link": "",
        "limit": limit.clamp(1, 32)
    })
}

pub fn create_chat_invite_link(chat_id: i64, name: &str, creates_join_request: bool) -> Value {
    json!({
        "@type": "createChatInviteLink",
        "chat_id": chat_id,
        "name": name,
        "expiration_date": 0,
        "member_limit": 0,
        "creates_join_request": creates_join_request
    })
}

pub fn get_chat_join_requests(chat_id: i64, limit: usize) -> Value {
    json!({
        "@type": "getChatJoinRequests",
        "chat_id": chat_id,
        "invite_link": "",
        "query": "",
        "offset_request": null,
        "limit": limit.clamp(1, 32)
    })
}

pub fn process_chat_join_request(chat_id: i64, user_id: i64, approve: bool) -> Value {
    json!({
        "@type": "processChatJoinRequest",
        "chat_id": chat_id,
        "user_id": user_id,
        "approve": approve
    })
}

pub fn create_chat_folder(folder: Value) -> Value {
    json!({"@type": "createChatFolder", "folder": folder})
}

pub fn edit_chat_folder(chat_folder_id: i32, folder: Value) -> Value {
    json!({"@type": "editChatFolder", "chat_folder_id": chat_folder_id, "folder": folder})
}

pub fn delete_chat_folder(chat_folder_id: i32) -> Value {
    json!({"@type": "deleteChatFolder", "chat_folder_id": chat_folder_id, "leave_chat_ids": []})
}

pub fn reorder_chat_folders(chat_folder_ids: Vec<i32>) -> Value {
    json!({
        "@type": "reorderChatFolders",
        "chat_folder_ids": chat_folder_ids,
        "main_chat_list_position": 0
    })
}

pub fn terminate_session(session_id: i64) -> Value {
    json!({"@type": "terminateSession", "session_id": session_id.to_string()})
}

pub fn terminate_all_other_sessions() -> Value {
    json!({"@type": "terminateAllOtherSessions"})
}

pub fn set_user_privacy_rules(setting_type: &str, rules: Value) -> Value {
    json!({
        "@type": "setUserPrivacySettingRules",
        "setting": {"@type": setting_type},
        "rules": rules
    })
}

pub fn set_password(old_password: &str, new_password: &str, new_hint: &str) -> Value {
    json!({
        "@type": "setPassword",
        "old_password": old_password,
        "new_password": new_password,
        "new_hint": new_hint,
        "set_recovery_email_address": false,
        "new_recovery_email_address": ""
    })
}

pub fn edit_message_scheduling_state(chat_id: i64, message_id: i64, state: Value) -> Value {
    json!({
        "@type": "editMessageSchedulingState",
        "chat_id": chat_id,
        "message_id": message_id,
        "scheduling_state": state
    })
}

pub fn translate_text(text: &str, to_language_code: &str) -> Value {
    json!({
        "@type": "translateText",
        "text": {"@type": "formattedText", "text": text, "entities": []},
        "to_language_code": to_language_code
    })
}

pub fn send_voice_note(chat_id: i64, path: &str, duration: i32, waveform_b64: &str) -> Value {
    json!({
        "@type": "sendMessage",
        "chat_id": chat_id,
        "topic_id": null,
        "reply_to": null,
        "options": null,
        "reply_markup": null,
        "input_message_content": {
            "@type": "inputMessageVoiceNote",
            "voice_note": {"@type": "inputFileLocal", "path": path},
            "duration": duration,
            "waveform": waveform_b64,
            "caption": null,
            "self_destruct_type": null
        }
    })
}

pub fn create_new_secret_chat(user_id: i64) -> Value {
    json!({"@type": "createNewSecretChat", "user_id": user_id})
}

pub fn set_chat_auto_delete_time(chat_id: i64, ttl: i32) -> Value {
    json!({
        "@type": "setChatMessageAutoDeleteTime",
        "chat_id": chat_id,
        "message_auto_delete_time": ttl
    })
}

pub fn mark_checklist_tasks(
    chat_id: i64,
    message_id: i64,
    done_ids: Vec<i32>,
    not_done_ids: Vec<i32>,
) -> Value {
    json!({
        "@type": "markChecklistTasksAsDone",
        "chat_id": chat_id,
        "message_id": message_id,
        "marked_as_done_task_ids": done_ids,
        "marked_as_not_done_task_ids": not_done_ids
    })
}

pub fn get_story(story_poster_chat_id: i64, story_id: i32) -> Value {
    json!({
        "@type": "getStory",
        "story_poster_chat_id": story_poster_chat_id,
        "story_sender_chat_id": story_poster_chat_id,
        "story_id": story_id,
        "only_local": false,
        "@extra": format!("story-detail:{story_poster_chat_id}:{story_id}")
    })
}

pub fn open_story(story_sender_chat_id: i64, story_id: i32) -> Value {
    json!({
        "@type": "openStory",
        "story_poster_chat_id": story_sender_chat_id,
        "story_sender_chat_id": story_sender_chat_id,
        "story_id": story_id
    })
}

pub fn close_story(story_sender_chat_id: i64, story_id: i32) -> Value {
    json!({
        "@type": "closeStory",
        "story_poster_chat_id": story_sender_chat_id,
        "story_sender_chat_id": story_sender_chat_id,
        "story_id": story_id
    })
}

pub fn call_protocol() -> Value {
    json!({
        "@type": "callProtocol",
        "udp_p2p": true,
        "udp_reflector": true,
        "min_layer": 65,
        "max_layer": 92,
        "library_versions": ["4.0.0"]
    })
}

pub fn create_call(user_id: i64, is_video: bool) -> Value {
    json!({
        "@type": "createCall",
        "user_id": user_id,
        "protocol": call_protocol(),
        "is_video": is_video
    })
}

pub fn accept_call(call_id: i32) -> Value {
    json!({
        "@type": "acceptCall",
        "call_id": call_id,
        "protocol": call_protocol()
    })
}

pub fn discard_call(call_id: i32, is_disconnected: bool, duration: i32, is_video: bool) -> Value {
    json!({
        "@type": "discardCall",
        "call_id": call_id,
        "is_disconnected": is_disconnected,
        "invite_link": "",
        "duration": duration,
        "is_video": is_video,
        "connection_id": "0"
    })
}

pub fn send_call_signaling_data(call_id: i32, data_base64: &str) -> Value {
    json!({
        "@type": "sendCallSignalingData",
        "call_id": call_id,
        "data": data_base64
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sent_text_and_synced_drafts_use_the_same_entities() {
        let input = "中文😀 **测试**";
        let sent = send_text(7, input.into(), Some(11), None);
        let text = &sent["input_message_content"]["text"];
        assert_eq!(sent["reply_to"]["message_id"], 11);
        assert_eq!(text["text"], "中文😀 测试");
        assert_eq!(text["entities"][0]["offset"], 5);
        assert_eq!(text["entities"][0]["length"], 2);
        let draft = set_draft(7, input, None);
        let text = &draft["draft_message"]["input_message_text"]["text"];
        assert_eq!(text, &sent["input_message_content"]["text"]);
        assert_eq!(crate::markdown::draft_source(text).as_deref(), Some(input));
    }

    #[test]
    fn reply_and_forward_keep_source_and_target_ids() {
        let reply = send_text(10, "你好".into(), Some(20), None);
        assert_eq!(reply["chat_id"], 10);
        assert_eq!(reply["reply_to"]["message_id"], 20);
        assert_eq!(reply["input_message_content"]["text"]["text"], "你好");
        let forward = forward(10, 20, 30);
        assert_eq!(forward["from_chat_id"], 10);
        assert_eq!(forward["chat_id"], 30);
        assert_eq!(forward["message_ids"], json!([20]));
    }

    #[test]
    fn search_and_history_tag_responses_with_chat_id() {
        assert_eq!(history(42, 100)["@extra"], "history:42");
        assert_eq!(search(42, "test".into())["@extra"], "search:42");
    }
}
