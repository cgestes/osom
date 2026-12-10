//! Outlook mail and calendar for a space's agent, through Microsoft Graph.
//! Mail stays read-only. Outlook emails a meeting's guests whenever the
//! meeting is created, changed or deleted, and Graph has no way to stop it:
//! the tools change only events without guests, and never a whole
//! recurring series, whose occurrences may each have guests of their own.
use super::{Api, CallError, Tools, endpoint, event_object, segment, text};
use crate::config::ResolvedSpace;
use axum::http::StatusCode;
use osom_integrations::{Access, MicrosoftAccess, MicrosoftService};
use reqwest::{RequestBuilder, Url};
use serde_json::{Map, Value, json};

/// What a page of mail keeps of each message: `read_outlook_mail` gives
/// the rest.
const MESSAGES: &str = "id,subject,from,receivedDateTime,bodyPreview,conversationId,hasAttachments,webLink";
const MESSAGE: &str = "id,subject,from,toRecipients,ccRecipients,receivedDateTime,body,conversationId,hasAttachments,webLink";
const CALENDARS: &str = "id,name,canEdit,isDefaultCalendar,owner";
/// What a list of events keeps of each, so a week of them stays short.
const EVENTS: &str = "id,subject,start,end,isAllDay,location,showAs,type,seriesMasterId,isCancelled";
const EVENT: &str = "id,subject,body,start,end,isAllDay,location,attendees,organizer,isOrganizer,recurrence,seriesMasterId,type,isCancelled,webLink";
/// What creating or changing an event returns of it: the agent wrote the rest.
const CHANGED: [&str; 5] = ["id", "subject", "start", "end", "webLink"];
/// IDs that stay the same when a message moves to another folder.
const IMMUTABLE_IDS: &str = r#"IdType="ImmutableId""#;
const HAS_GUESTS: &str = "This event has guests: Outlook would email them about the change, so it can't be changed here. Suggest the person changes it in Outlook.";
const NO_GUESTS: &str = "Outlook would email the guests an invitation, so the event can't have attendees here. Create it without them, and suggest the person invites them in Outlook.";
const SERIES: &str = "This is a whole recurring series: Outlook would email the guests of any occurrence someone invited people to, so it can't be changed here. Change or delete its occurrences one by one (search_outlook_events gives their IDs), or suggest the person changes the series in Outlook.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::integrations) enum Tool {
    SearchMail,
    ReadMail,
    Calendars,
    Events,
    Event,
    CreateEvent,
    UpdateEvent,
    DeleteEvent,
}
use Tool::*;

impl Tools for MicrosoftAccess {
    type Tool = Tool;
    const TOOLS: &'static [Tool] = &[SearchMail, ReadMail, Calendars, Events, Event, CreateEvent, UpdateEvent, DeleteEvent];
    const SERVER: &'static str = "osom-microsoft";

    fn needs(tool: Tool) -> &'static [(MicrosoftService, Access)] {
        use Access::{Read, Write};
        use MicrosoftService::{Calendar, Mail};
        match tool {
            SearchMail | ReadMail => &[(Mail, Read)],
            Calendars | Events | Event => &[(Calendar, Read)],
            CreateEvent | UpdateEvent | DeleteEvent => &[(Calendar, Write)],
        }
    }

    fn spec(tool: Tool) -> (&'static str, &'static str, &'static [&'static str], &'static [&'static str]) {
        match tool {
            SearchMail => (
                "search_outlook_mail",
                "Search Outlook mail in every folder with Microsoft's search syntax (KQL), such as from:sam subject:invoice, or plain words. Omit query to list the newest messages. Gives each message's ID, subject, sender, time and a preview; read_outlook_mail gives its text.",
                &[],
                &["query", "page_token"],
            ),
            ReadMail => ("read_outlook_mail", "Read an Outlook message by ID: its sender, recipients, time and text.", &["id"], &[]),
            Calendars => (
                "list_outlook_calendars",
                "List the Outlook calendars of this account, with their IDs and whether it can edit them.",
                &[],
                &["page_token"],
            ),
            Events => (
                "search_outlook_events",
                "List the events of an Outlook calendar from time_min to time_max, soonest first, recurring ones as each occurrence. Times are RFC 3339, such as 2026-12-02T00:00:00+01:00. Optionally keep the events whose subject or place contains query. read_outlook_event gives an event's description and guests.",
                &["time_min", "time_max"],
                &["query", "calendar_id", "time_zone", "page_token"],
            ),
            Event => (
                "read_outlook_event",
                "Read an Outlook event by ID: its description, place, organizer, guests and recurrence.",
                &["id"],
                &["time_zone"],
            ),
            CreateEvent => (
                "create_outlook_event",
                "Create an event on an Outlook calendar from a Microsoft Graph event object. It can't have attendees: Outlook would email them an invitation.",
                &["event"],
                &["calendar_id"],
            ),
            UpdateEvent => (
                "update_outlook_event",
                "Change an Outlook event: only the fields of the Microsoft Graph event object given. An event with guests, or a whole recurring series, can't be changed here: Outlook would email them.",
                &["id", "event"],
                &[],
            ),
            DeleteEvent => (
                "delete_outlook_event",
                "Delete an Outlook event by ID. An event with guests, or a whole recurring series, can't be deleted here: Outlook would email them.",
                &["id"],
                &[],
            ),
        }
    }

    fn argument(key: &str) -> Option<Value> {
        Some(match key {
            "event" => json!({"type":"object","description":"A Microsoft Graph event: subject, start and end as {dateTime, timeZone} (such as {\"dateTime\":\"2026-12-02T09:00:00\",\"timeZone\":\"Europe/Paris\"}), and optionally body {contentType, content}, location {displayName}, isAllDay (with times at midnight), showAs and recurrence. No attendees."}),
            "calendar_id" => json!({"type":"string","description":"Defaults to the account's own calendar."}),
            "time_zone" => json!({"type":"string","description":"The time zone of the times returned, such as Europe/Paris. Defaults to UTC."}),
            "page_token" => json!({"type":"string","description":"The next_page_token the previous page gave."}),
            _ => return None,
        })
    }

    /// Graph says why in its answer: its code and message.
    fn describe(status: StatusCode, body: &[u8]) -> String {
        let error = serde_json::from_slice::<Value>(body).unwrap_or(Value::Null);
        let error = &error["error"];
        if status == StatusCode::TOO_MANY_REQUESTS {
            return "Microsoft Graph is limiting requests (HTTP 429). Try again in a minute.".into();
        }
        match (error["code"].as_str(), error["message"].as_str()) {
            (Some(code), Some(message)) => format!("Microsoft Graph refused it (HTTP {}, {code}): {message}", status.as_u16()),
            _ => format!("Microsoft Graph returned HTTP {}.", status.as_u16()),
        }
    }

    async fn call(api: &Api<'_>, tool: Tool, args: &Value, _: MicrosoftAccess, _: ResolvedSpace) -> Result<Value, CallError> {
        let graph = Graph { api, args };
        match tool {
            SearchMail => graph.search_mail().await,
            ReadMail => graph.read_mail().await,
            Calendars => {
                let url = endpoint(&api.integrations.graph, &["me", "calendars"])?;
                graph.page(url, &[("$select", CALENDARS), ("$top", "50")], &[]).await
            }
            Events => graph.events().await,
            Event => {
                let req = graph.get(graph.event()?, &[("$select", EVENT)]).header("Prefer", graph.prefer(&[r#"outlook.body-content-type="text""#])?);
                Ok(without_odata(api.json(req).await?))
            }
            CreateEvent => {
                let body = graph.body()?;
                let req = api.http.post(graph.calendar("events")?).header("Prefer", IMMUTABLE_IDS).json(body);
                Ok(changed(api.json(req).await?))
            }
            UpdateEvent => {
                let body = graph.body()?;
                graph.without_guests().await?;
                let req = api.http.patch(graph.event()?).header("Prefer", IMMUTABLE_IDS).json(body);
                Ok(changed(api.json(req).await?))
            }
            DeleteEvent => {
                graph.without_guests().await?;
                api.json(api.http.delete(graph.event()?).header("Prefer", IMMUTABLE_IDS)).await?;
                Ok(json!({"deleted": text(args, "id")?}))
            }
        }
    }
}

/// Microsoft Graph, asked with the arguments of one tool call.
struct Graph<'a> {
    api: &'a Api<'a>,
    args: &'a Value,
}

impl Graph<'_> {
    fn get(&self, mut url: Url, query: &[(&str, &str)]) -> RequestBuilder {
        url.query_pairs_mut().extend_pairs(query);
        self.api.http.get(url)
    }

    /// The `Prefer` header: immutable IDs, the times in `time_zone`, and
    /// `more`.
    fn prefer(&self, more: &[&str]) -> Result<String, String> {
        let zone = match text(self.args, "time_zone") {
            Ok(zone) => zone.trim(),
            Err(_) => "UTC",
        };
        if zone.len() > 64 || !zone.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_+- ".contains(&b)) {
            return Err("Invalid time_zone.".into());
        }
        let zone = format!(r#"outlook.timezone="{zone}""#);
        Ok([IMMUTABLE_IDS, &zone].into_iter().chain(more.iter().copied()).collect::<Vec<_>>().join(", "))
    }

    /// One page of the list at `url`: the first, with `query`, or the one
    /// `page_token` names. It gives the items and the next page's token.
    async fn page(&self, mut url: Url, query: &[(&str, &str)], prefer: &[&str]) -> Result<Value, CallError> {
        match self.args["page_token"].as_str().filter(|t| !t.is_empty()) {
            // Only the query of Graph's next link: the token can't send the request elsewhere.
            Some(token) if token.len() <= 8192 && !token.contains(['#', '\r', '\n']) => url.set_query(Some(token)),
            Some(_) => return Err("Invalid page_token.".into()),
            None => {
                url.query_pairs_mut().extend_pairs(query);
                // A space as `%20`: `+` is a space only in forms.
                let query = url.query().map(|q| q.replace('+', "%20"));
                url.set_query(query.as_deref());
            }
        }
        let req = self.api.http.get(url).header("Prefer", self.prefer(prefer)?);
        let mut page = self.api.json(req).await?;
        let items: Vec<Value> = match page["value"].take() {
            Value::Array(items) => items.into_iter().map(without_odata).collect(),
            _ => Vec::new(),
        };
        let next = page["@odata.nextLink"].as_str().and_then(|link| Url::parse(link).ok()).and_then(|link| link.query().map(str::to_owned));
        Ok(json!({"items": items, "next_page_token": next}))
    }

    /// `search_outlook_mail`: Graph searches every folder; without a query,
    /// the newest messages first.
    async fn search_mail(&self) -> Result<Value, CallError> {
        let url = endpoint(&self.api.integrations.graph, &["me", "messages"])?;
        match self.args["query"].as_str().map(str::trim).filter(|q| !q.is_empty()) {
            Some(query) => {
                let search = format!("\"{}\"", query.replace('\\', "\\\\").replace('"', "\\\""));
                self.page(url, &[("$search", &search), ("$select", MESSAGES), ("$top", "25")], &[]).await
            }
            None => self.page(url, &[("$orderby", "receivedDateTime desc"), ("$select", MESSAGES), ("$top", "25")], &[]).await,
        }
    }

    /// `read_outlook_mail`: the message's text, as Outlook renders HTML to
    /// text.
    async fn read_mail(&self) -> Result<Value, CallError> {
        let id = segment(text(self.args, "id")?, "message ID")?;
        let url = endpoint(&self.api.integrations.graph, &["me", "messages", id])?;
        let prefer = [IMMUTABLE_IDS, r#"outlook.body-content-type="text""#].join(", ");
        let mut message = without_odata(self.api.json(self.get(url, &[("$select", MESSAGE)]).header("Prefer", prefer)).await?);
        message["text"] = message["body"]["content"].take();
        message.as_object_mut().map(|fields| fields.remove("body"));
        Ok(message)
    }

    /// `search_outlook_events`: the calendar's view of the time range, its
    /// recurring events as each occurrence.
    async fn events(&self) -> Result<Value, CallError> {
        let url = self.calendar("calendarView")?;
        let (start, end) = (text(self.args, "time_min")?, text(self.args, "time_max")?);
        let query = [("startDateTime", start), ("endDateTime", end), ("$orderby", "start/dateTime"), ("$top", "50"), ("$select", EVENTS)];
        let mut page = self.page(url, &query, &[]).await?;
        if let Some(words) = self.args["query"].as_str().map(str::trim).filter(|q| !q.is_empty()) {
            let words = words.to_lowercase();
            let matches = |event: &Value| {
                [&event["subject"], &event["location"]["displayName"]]
                    .iter()
                    .any(|field| field.as_str().is_some_and(|s| s.to_lowercase().contains(&words)))
            };
            if let Some(items) = page["items"].as_array_mut() {
                items.retain(matches);
            }
        }
        Ok(page)
    }

    /// `me/<leaf>`, or under the calendar the agent named.
    fn calendar(&self, leaf: &str) -> Result<Url, String> {
        let graph = &self.api.integrations.graph;
        match text(self.args, "calendar_id") {
            Ok(calendar) => endpoint(graph, &["me", "calendars", segment(calendar.trim(), "calendar ID")?, leaf]),
            Err(_) => endpoint(graph, &["me", leaf]),
        }
    }

    /// The event the agent named, by its ID alone: Graph finds it in any of
    /// the account's calendars.
    fn event(&self) -> Result<Url, String> {
        let id = segment(text(self.args, "id")?, "event ID")?;
        endpoint(&self.api.integrations.graph, &["me", "events", id])
    }

    /// The event object the agent gave, without guests. Graph may take a
    /// property's name in any case, so `Attendees` counts too.
    fn body(&self) -> Result<&Map<String, Value>, String> {
        let fields = event_object(self.args)?;
        let guests = |(key, value): (&String, &Value)| {
            key.split('@').next().is_some_and(|name| name.eq_ignore_ascii_case("attendees"))
                && !value.as_array().is_some_and(Vec::is_empty)
        };
        if fields.iter().any(guests) {
            return Err(NO_GUESTS.into());
        }
        Ok(fields)
    }

    /// Refuse an event with guests, or a whole recurring series, before
    /// changing or deleting it. Graph's v1.0 can't list all of a series'
    /// changed occurrences, which can each have guests of their own.
    async fn without_guests(&self) -> Result<(), CallError> {
        let event = self.api.json(self.get(self.event()?, &[("$select", "attendees,type")]).header("Prefer", IMMUTABLE_IDS)).await?;
        if event["attendees"].as_array().is_some_and(|guests| !guests.is_empty()) {
            return Err(HAS_GUESTS.into());
        }
        if event["type"] == "seriesMaster" {
            return Err(SERIES.into());
        }
        Ok(())
    }
}

/// `value` without Graph's `@odata` annotations.
fn without_odata(mut value: Value) -> Value {
    if let Some(fields) = value.as_object_mut() {
        fields.retain(|key, _| !key.starts_with("@odata"));
    }
    value
}

/// What a change returns of the event.
fn changed(event: Value) -> Value {
    CHANGED.iter().map(|key| (key.to_string(), event[key].clone())).collect::<Map<_, _>>().into()
}
