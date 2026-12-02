//! Google Calendar for a space's agent: the account's calendars and their
//! events. Changing an event never emails its guests (`sendUpdates=none`).
use super::{endpoint, paged, segment, text};
use reqwest::{Client, RequestBuilder, Url};
use serde_json::{Map, Value};

/// What reading an event returns of it.
const EVENT: &str = "id,status,summary,description,location,start,end,attendees(email,displayName,responseStatus),\
    organizer(email,displayName),recurrence,recurringEventId,hangoutLink,htmlLink";
/// What a list keeps of each event, so a week of them stays short: the
/// description and guests come with `read_event`.
const EVENTS: &str = "nextPageToken,timeZone,items(id,status,summary,location,start,end,recurringEventId)";
/// What creating or changing an event returns: the agent wrote the rest.
const CHANGED: &str = "id,status,summary,start,end,htmlLink";
const QUIET: (&str, &str) = ("sendUpdates", "none");

/// The Calendar API at `base`, asked with the arguments of one tool call.
pub(super) struct Calendar<'a> {
    pub http: &'a Client,
    pub base: &'a str,
    pub args: &'a Value,
}

impl Calendar<'_> {
    /// `list_calendars`
    pub fn list(&self) -> Result<RequestBuilder, String> {
        let url = endpoint(self.base, &["users", "me", "calendarList"])?;
        let fields = "nextPageToken,items(id,summary,primary,accessRole,timeZone)";
        Ok(paged(self.http.get(url).query(&[("fields", fields)]), self.args))
    }

    /// `search_events`: recurring events come as their occurrences, soonest first.
    pub fn search(&self) -> Result<RequestBuilder, String> {
        let mut req = self.http.get(self.events()?).query(&[
            ("timeMin", text(self.args, "time_min")?),
            ("singleEvents", "true"),
            ("orderBy", "startTime"),
            ("maxResults", "50"),
            ("fields", EVENTS),
        ]);
        for (arg, param) in [("time_max", "timeMax"), ("query", "q")] {
            if let Ok(value) = text(self.args, arg) {
                req = req.query(&[(param, value)]);
            }
        }
        Ok(paged(req, self.args))
    }

    /// `read_event`
    pub fn read(&self) -> Result<RequestBuilder, String> {
        Ok(self.http.get(self.event()?).query(&[("fields", EVENT)]))
    }

    /// `create_event`
    pub fn create(&self) -> Result<RequestBuilder, String> {
        Ok(self.http.post(self.events()?).query(&[QUIET, ("fields", CHANGED)]).json(self.body()?))
    }

    /// `update_event`: only the fields given change.
    pub fn update(&self) -> Result<RequestBuilder, String> {
        Ok(self.http.patch(self.event()?).query(&[QUIET, ("fields", CHANGED)]).json(self.body()?))
    }

    /// `delete_event`
    pub fn delete(&self) -> Result<RequestBuilder, String> {
        Ok(self.http.delete(self.event()?).query(&[QUIET]))
    }

    /// `calendar_id`, or the account's own calendar.
    fn calendar(&self) -> Result<&str, String> {
        text(self.args, "calendar_id").map_or(Ok("primary"), |id| segment(id.trim(), "calendar ID"))
    }

    fn events(&self) -> Result<Url, String> {
        endpoint(self.base, &["calendars", self.calendar()?, "events"])
    }

    fn event(&self) -> Result<Url, String> {
        let id = segment(text(self.args, "id")?, "event ID")?;
        endpoint(self.base, &["calendars", self.calendar()?, "events", id])
    }

    /// The event object the agent gave.
    fn body(&self) -> Result<&Map<String, Value>, String> {
        self.args["event"]
            .as_object()
            .filter(|fields| !fields.is_empty())
            .ok_or_else(|| "Missing event object.".into())
    }
}
