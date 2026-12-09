use super::*;

#[derive(Deserialize)]
struct ConnectedBot {
    username: String,
    channel: Option<TelegramChannelId>,
    /// What Telegram calls the person just let in, when it said.
    #[serde(default)]
    name: Option<TelegramName>,
}

impl ZeroClaw {
    pub async fn space_connections(&self, id: &str) -> Result<Connections> {
        self.get(&format!("/api/spaces/{}/connections", encode(id)))
            .await
    }

    /// The space's connections, with whether each Telegram bot reads every
    /// message in its groups (`TelegramChannel::reads_groups`). The gateway
    /// asks Telegram for it, so it can take a few seconds more.
    pub async fn space_connections_checked(&self, id: &str) -> Result<Connections> {
        self.get(&format!("/api/spaces/{}/connections?telegram_privacy=true", encode(id)))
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

    /// Verify a new bot's token and start its one-time Start link: whoever
    /// taps Start with it gets the bot. A bot ZeroClaw already runs is refused,
    /// and takes a username instead (`connect_verified_telegram`).
    pub async fn start_telegram_claim(&self, id: &str, token: &str) -> Result<TelegramClaim> {
        let path = format!("/api/spaces/{}/connections/telegram/claim", encode(id));
        self.send_json(Method::POST, &path, &json!({"token":token}), "Telegram Start link", None)
            .await
    }

    /// Where this device's Start link stands, if it has one.
    pub async fn telegram_claim(&self, id: &str) -> Result<Option<TelegramClaim>> {
        self.get(&format!("/api/spaces/{}/connections/telegram/claim", encode(id)))
            .await
    }

    pub async fn cancel_telegram_claim(&self, id: &str) -> Result<()> {
        self.connection_action(id, "telegram/claim/cancel", json!({})).await
    }

    /// A one-time invite link to `channel`, a bot ZeroClaw already runs:
    /// whoever opens it and taps Start can chat with the bot. No token or
    /// username is needed.
    pub async fn start_telegram_invite(&self, id: &str, channel: &TelegramChannelId) -> Result<TelegramInvite> {
        let path = format!("/api/spaces/{}/connections/telegram/invite", encode(id));
        self.send_json(Method::POST, &path, &json!({"channel": channel}), "Telegram invite link", None)
            .await
    }

    /// Whether someone used the invite `invite`, and who.
    pub async fn telegram_invite(&self, id: &str, invite: &str) -> Result<TelegramClaim> {
        self.get(&format!("/api/spaces/{}/connections/telegram/invite/{}", encode(id), encode(invite)))
            .await
    }

    pub async fn cancel_telegram_invite(&self, id: &str, invite: &str) -> Result<()> {
        self.connection_action(id, &format!("telegram/invite/{}/cancel", encode(invite)), json!({})).await
    }

    pub async fn telegram_health(&self, id: &str, channel: &TelegramChannelId) -> Result<TelegramHealth> {
        self.get(&format!(
            "/api/spaces/{}/connections/telegram/status?channel={}",
            encode(id),
            encode(channel.as_str())
        ))
        .await
    }

    pub async fn connect_telegram(&self, id: &str, token: &str, identity: &str) -> Result<String> {
        Ok(self.save_telegram(id, token, identity).await?.username)
    }

    async fn save_telegram(&self, id: &str, token: &str, identity: &str) -> Result<ConnectedBot> {
        let path = format!("/api/spaces/{}/connections/telegram", encode(id));
        self.send_json(
            Method::POST,
            &path,
            &json!({ "token":token, "identity":identity }),
            "Telegram",
            None,
        )
        .await
    }

    /// Let `identity` chat with a verified bot. Returns the bot with that
    /// person, named as Telegram calls them when it said.
    pub async fn connect_verified_telegram(
        &self,
        id: &str,
        token: &str,
        identity: &str,
        verified: &VerifiedBot,
    ) -> Result<TelegramChannel> {
        let bot = self.save_telegram(id, token, identity).await?;
        let person = identity.trim().trim_start_matches('@').to_owned();
        Ok(TelegramChannel {
            username: Some(bot.username),
            names: bot.name.map(|name| [(person.clone(), name)].into()).unwrap_or_default(),
            people: vec![person.clone()],
            reads_groups: verified.reads_groups,
            connected_by: Some(person),
            ..TelegramChannel::new(bot.channel.unwrap_or_else(|| verified.channel.clone()))
        })
    }

    /// Turn Telegram's group privacy off for `channel`'s bot, so it sees
    /// every message in its groups (`TelegramChannel::reads_groups`). The
    /// gateway changes it with the bot's token from ZeroClaw's config; its
    /// refusal says how to do it in BotFather instead.
    pub async fn let_telegram_read_groups(&self, id: &str, channel: &TelegramChannelId) -> Result<()> {
        self.connection_action(id, "telegram/privacy", json!({ "channel": channel })).await
    }

    /// Ask Telegram what the people who can chat with `channel`'s bot are
    /// called, for the numeric IDs it hasn't named yet. The gateway asks with
    /// the bot's token from ZeroClaw's config, or with `token` when it can't
    /// read that one (`TelegramChannel::token_readable`). It keeps the names
    /// it finds, by ID, and never the token.
    pub async fn look_up_telegram_names(
        &self,
        id: &str,
        channel: &TelegramChannelId,
        token: Option<&str>,
    ) -> Result<std::collections::BTreeMap<String, TelegramName>> {
        let path = format!("/api/spaces/{}/connections/telegram/people/names", encode(id));
        let mut body = json!({ "channel": channel });
        if let Some(token) = token {
            body["token"] = json!(token);
        }
        self.send_json(Method::POST, &path, &body, "Telegram names", None)
            .await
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

    /// The callback is served outside the optional /_zeroclaw API prefix.
    pub fn google_callback_url(&self) -> String {
        let base = resolve_url(&self.base);
        let gateway = base.trim_end_matches('/');
        format!(
            "{}/_osom/google/callback",
            gateway.strip_suffix("/_zeroclaw").unwrap_or(gateway)
        )
    }

    pub async fn start_google_for_gateway(
        &self,
        id: &str,
        access: GoogleAccess,
        client_json: Option<String>,
    ) -> Result<()> {
        let callback = self.google_callback_url();
        let Some(client) = client_json else {
            return self
                .connection_action(
                    id,
                    "google/start",
                    json!({"access": access, "callback_url": callback}),
                )
                .await;
        };
        let url = reqwest::Url::parse(&callback).map_err(|_| "Invalid gateway address.")?;
        if !(url.scheme() == "https"
            || (url.scheme() == "http"
                && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
        {
            return Err(
                "Connect to the gateway over HTTPS before sending a Google Web client.".into(),
            );
        }
        if client.len() > 6144 {
            return Err("Choose a Google Web client JSON file of up to 6 KiB.".into());
        }
        let endpoint = resolve_url(&format!(
            "{}/api/spaces/{}/connections/google/start",
            self.base,
            encode(id)
        ));
        let body =
            json!({"access": access, "callback_url": callback, "client_json": client}).to_string();
        ok(post_client_json(&endpoint, self.token()?, &body).await?)?;
        Ok(())
    }

    pub async fn confirm_google(&self, id: &str, ticket: &str) -> Result<()> {
        self.connection_action(id, "google/confirm", json!({"ticket":ticket}))
            .await
    }

    /// Save less Google access for the connected account, without asking
    /// Google again. More access goes through `start_google`.
    pub async fn narrow_google(&self, id: &str, access: GoogleAccess) -> Result<()> {
        self.connection_action(id, "google/access", serde_json::to_value(access).map_err(|e| e.to_string())?)
            .await
    }

    /// Ask Google which permissions the space's account still grants. The
    /// gateway keeps the answer in the account's `scopes`.
    pub async fn check_google(&self, id: &str) -> Result<GoogleAccount> {
        let path = format!("/api/spaces/{}/connections/google/check", encode(id));
        self.send_json(Method::POST, &path, &json!({}), "Check Google permissions", None)
            .await
    }

    /// Ask the gateway to restart ZeroClaw's channels again, after it
    /// couldn't (`Connections::channels_outdated`), so Telegram and Slack get
    /// the agent's current tools.
    pub async fn restart_channels(&self, id: &str) -> Result<()> {
        self.connection_action(id, "channels/restart", json!({})).await
    }

    pub async fn disconnect_google(&self, id: &str) -> Result<()> {
        self.connection_action(id, "google/disconnect", json!({}))
            .await
    }

    /// Stop `person` (a username or numeric ID) from chatting with a bot.
    pub async fn remove_telegram_person(&self, id: &str, channel: &TelegramChannelId, person: &str) -> Result<()> {
        self.connection_action(id, "telegram/people/remove", json!({ "channel": channel, "person": person }))
            .await
    }

    pub async fn disconnect_telegram(&self, id: &str, channel: &TelegramChannelId) -> Result<()> {
        self.connection_action(id, "telegram/disconnect", json!({ "channel": channel }))
            .await
    }

    /// Have the space's bot post a short test message in Telegram chat
    /// `chat_id`, naming `topic`, the topic it is linked to. Gives the bot
    /// that posted it (`@family_bot`), or why none could, in words for the
    /// user.
    pub async fn test_telegram_chat(&self, id: &str, chat_id: &str, topic: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct Sent {
            bot: String,
        }
        let path = format!("/api/spaces/{}/connections/telegram/test", encode(id));
        let sent: Sent = self
            .send_json(Method::POST, &path, &json!({ "chat_id": chat_id, "topic": topic }), "Telegram test", None)
            .await?;
        Ok(sent.bot)
    }
}

/// A redirect must never forward a space's OAuth client secret to another recipient.
#[cfg(not(target_arch = "wasm32"))]
async fn post_client_json(endpoint: &str, token: &str, body: &str) -> Result<Reply> {
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    request(
        &http,
        Method::POST,
        endpoint.into(),
        vec![
            ("Authorization".into(), format!("Bearer {token}")),
            ("Content-Type".into(), "application/json".into()),
        ],
        Some(body.into()),
    )
    .await
}

#[cfg(target_arch = "wasm32")]
async fn post_client_json(endpoint: &str, token: &str, body: &str) -> Result<Reply> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{Headers, RequestInit, RequestRedirect, Response};
    let error = |_| "Could not send the Google client directly to this gateway.".to_string();
    let options = RequestInit::new();
    options.set_method("POST");
    options.set_redirect(RequestRedirect::Error);
    options.set_body(&body.into());
    let headers = Headers::new().map_err(error)?;
    headers
        .set("Content-Type", "application/json")
        .map_err(error)?;
    headers
        .set("Authorization", &format!("Bearer {token}"))
        .map_err(error)?;
    options.set_headers_headers(&headers);
    let window = web_sys::window().ok_or("The browser is unavailable.")?;
    let response: Response = JsFuture::from(window.fetch_with_str_and_init(endpoint, &options))
        .await
        .map_err(error)?
        .dyn_into()
        .map_err(error)?;
    let text = JsFuture::from(response.text().map_err(error)?)
        .await
        .map_err(error)?;
    Ok(Reply {
        status: response.status(),
        body: text.as_string().unwrap_or_default(),
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn google_client_uses_the_gateway_callback_and_requires_secure_transport() {
        let gateway = ZeroClaw::new("https://example.test:8444/notes/_zeroclaw", None);
        assert_eq!(
            gateway.google_callback_url(),
            "https://example.test:8444/notes/_osom/google/callback"
        );
        let insecure = ZeroClaw::new("http://gateway.example.test", None);
        let error = insecure
            .start_google_for_gateway("family", GoogleAccess::default(), Some("fixture".into()))
            .await
            .unwrap_err();
        assert!(error.contains("HTTPS"));
    }
}
