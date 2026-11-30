//! The names of the Telegram groups a space's bots are in, which ZeroClaw
//! doesn't keep: the server asks Telegram with each bot.
use super::*;

impl ZeroClaw {
    /// Look up Telegram groups by chat id (`-100…`) with the bots of space
    /// `id`: each once, in the order asked. An error is in words for the user.
    pub async fn telegram_chats(&self, id: &str, chats: &[String]) -> Result<Vec<TelegramChat>> {
        let path = format!("/api/spaces/{}/connections/telegram/chats", encode(id));
        self.send_json(Method::POST, &path, &json!({ "chats": chats }), "Telegram groups", None)
            .await
            .map_err(without_status)
    }
}
