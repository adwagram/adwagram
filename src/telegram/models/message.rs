use serde_json::Value;

use crate::i18n::gettext;

pub(crate) fn message_preview(message: Option<&Value>) -> String {
    message
        .and_then(|message| message.get("content"))
        .map_or_else(
            || gettext("No messages yet"),
            |content| message_content_preview(Some(content)),
        )
}

pub(crate) fn message_content_preview(content: Option<&Value>) -> String {
    let Some(content) = content else {
        return gettext("No messages yet");
    };

    for text in [
        content.pointer("/text/text").and_then(Value::as_str),
        content.pointer("/caption/text").and_then(Value::as_str),
    ]
    .into_iter()
    .flatten()
    {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            return text;
        }
    }

    match content.get("@type").and_then(Value::as_str) {
        Some("messageAnimatedEmoji") => content
            .get("emoji")
            .or_else(|| content.pointer("/animated_emoji/sticker/emoji"))
            .or_else(|| content.pointer("/sticker/emoji"))
            .and_then(Value::as_str)
            .filter(|emoji| !emoji.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| gettext("Emoji")),
        Some("messageAnimation") => gettext("Animation"),
        Some("messageAudio") => gettext("Audio"),
        Some("messageCall") => gettext("Call"),
        Some("messageContact") => gettext("Contact"),
        Some("messageDice") => gettext("Dice"),
        Some("messageDocument") => gettext("File"),
        Some("messageGame") => gettext("Game"),
        Some("messageLocation") => gettext("Location"),
        Some("messagePhoto") | Some("messageExpiredPhoto") => gettext("Photo"),
        Some("messagePoll") => gettext("Poll"),
        Some("messageSticker") => gettext("Sticker"),
        Some("messageVenue") => gettext("Venue"),
        Some("messageVideo") | Some("messageExpiredVideo") => gettext("Video"),
        Some("messageVideoNote") => gettext("Video message"),
        Some("messageVoiceNote") => gettext("Voice message"),
        Some("messageChatAddMembers") => gettext("Members were added to the chat"),
        Some("messageChatJoinByLink") => gettext("A member joined the chat via an invite link"),
        Some("messageChatJoinByRequest") => {
            gettext("A member joined the chat after a join request")
        }
        Some("messageChatDeleteMember") => gettext("A member left the chat"),
        Some("messageContactRegistered") => gettext("A contact joined Telegram"),
        _ => gettext("Message"),
    }
}