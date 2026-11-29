use super::*;

impl ZeroClaw {
    pub async fn space_connections(&self, id: &str) -> Result<Connections> {
        self.get(&format!("/api/spaces/{}/connections", encode(id)))
            .await
    }

    async fn connection_action(&self, id: &str, action: &str, body: Value) -> Result<()> {
        let path = format!("/api/spaces/{}/connections/{action}", encode(id));
        self.send_json::<Value>(Method::POST, &path, &body, action, None)
            .await?;
        Ok(())
    }

    pub async fn verify_telegram(&self, id: &str, token: &str) -> Result<VerifiedBot> {
        let path = format!("/api/spaces/{}/connections/telegram/verify", encode(id));
        self.send_json(
            Method::POST,
            &path,
            &json!({"token":token}),
            "Verify Telegram bot",
            None,
        )
        .await
    }

    pub async fn telegram_health(&self, id: &str, channel: &str) -> Result<TelegramHealth> {
        self.get(&format!(
            "/api/spaces/{}/connections/telegram/status?channel={}",
            encode(id),
            encode(channel)
        ))
        .await
    }

    pub async fn connect_telegram(&self, id: &str, token: &str, identity: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Bot {
            username: String,
        }
        let path = format!("/api/spaces/{}/connections/telegram", encode(id));
        let bot: Bot = self
            .send_json(
                Method::POST,
                &path,
                &json!({ "token": token, "identity": identity }),
                "Telegram",
                None,
            )
            .await?;
        Ok(bot.username)
    }

    pub async fn google_sign_in(&self, id: &str) -> Result<Option<GoogleSignIn>> {
        self.get(&format!(
            "/api/spaces/{}/connections/google/sign-in",
            encode(id)
        ))
        .await
    }

    pub async fn start_google(&self, id: &str, access: GoogleAccess) -> Result<()> {
        self.connection_action(id, "google/start", json!(access))
            .await
    }

    pub async fn confirm_google(&self, id: &str, ticket: &str) -> Result<()> {
        self.connection_action(id, "google/confirm", json!({"ticket":ticket}))
            .await
    }

    pub async fn disconnect_google(&self, id: &str) -> Result<()> {
        self.connection_action(id, "google/disconnect", json!({}))
            .await
    }

    pub async fn disconnect_telegram(&self, id: &str, channel: &str) -> Result<()> {
        self.connection_action(id, "telegram/disconnect", json!({ "channel": channel }))
            .await
    }
}
