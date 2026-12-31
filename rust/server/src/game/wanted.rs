use super::economy::numbers;
use super::*;
use rusqlite::params;

impl Game {
    fn wanted_entry(&self, id: i64) -> Option<&Value> {
        self.content.row("wanted", "p_wantedposterentrytable", id)
    }
    fn wanted_poster(&self, id: i64) -> Option<&Value> {
        self.content.row("wanted", "p_wantedpostertable", id)
    }
    pub(super) fn wanted_mode_two_entered(&self) -> Result<bool> {
        Ok(query(
            self.db()?,
            "SELECT entry,poster FROM qy_wanted_entry WHERE role=?1",
            [self.role()?],
        )?
        .iter()
        .any(|r| {
            self.wanted_poster(i(r, "poster"))
                .is_some_and(|p| i(p, "WantedMode") == 2)
        }))
    }
    fn wanted_play_id(&self) -> Result<i64> {
        Ok(
            ((crate::now() as i64 % 4_000_000_000) * 1000 + self.role()? % 1000)
                .clamp(1, 4_294_967_295),
        )
    }
    pub(super) fn wanted(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        let out = match name {
            "CS_WANTED_OUTSIDE_DATA" => {
                let group = i(r, "group_id");
                let posters: Vec<&Value> = self
                    .content
                    .table("wanted", "p_wantedpostertable")
                    .iter()
                    .filter(|p| i(p, "Group") == group)
                    .collect();
                if posters.is_empty() {
                    return Ok(Some(vec![self.r(
                        "SC_WANTED_OUTSIDE_DATA",
                        json!({"result":self.invalid()?}),
                    )?]));
                }
                let counts: std::collections::HashMap<i64, i64> = query(
                    self.db()?,
                    "SELECT entry,count FROM qy_wanted_entry WHERE role=?1",
                    [self.role()?],
                )?
                .into_iter()
                .map(|row| (i(&row, "entry"), i(&row, "count")))
                .collect();
                let mut types = Vec::new();
                for poster in posters {
                    let poster_id = i(poster, "ID");
                    let wanted_list: Vec<_> = self
                        .content
                        .table("wanted", "p_wantedposterentrytable")
                        .iter()
                        .filter(|e| i(e, "WantedPosterID") == poster_id)
                        .map(|e| {
                            json!({"id":i(e,"ID"),"finish_count":counts.get(&i(e,"ID")).copied().unwrap_or(0)})
                        })
                        .collect();
                    types.push(json!({
                        "type_id": poster_id,
                        "wanted_list": wanted_list,
                        "current_id": 0,
                        "current_step": 0
                    }));
                }
                types.sort_by_key(|v| v["type_id"].as_i64().unwrap_or(0));
                vec![self.r(
                    "SC_WANTED_OUTSIDE_DATA",
                    json!({
                        "result":0,
                        "wanted_types":types,
                        "stamina_week_free_remaining":0,
                        "choose_drops":[],
                        "switches":[]
                    }),
                )?]
            }
            "CS_ENTER_WANTED" => {
                let entry_id = i(r, "id");
                let _ = numbers(r, "character_ids");
                let result = (|| -> Result<i32> {
                    let Some(entry) = self.wanted_entry(entry_id) else {
                        return self.invalid();
                    };
                    let poster_id = i(entry, "WantedPosterID");
                    let Some(poster) = self.wanted_poster(poster_id) else {
                        return self.invalid();
                    };
                    let map = i(poster, "MapID");
                    if !self.content.maps.contains_key(&map) {
                        return self.invalid();
                    }
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_entry VALUES(?1,?2,?3,?4,0) ON CONFLICT(role,entry) DO UPDATE SET poster=excluded.poster,entered=excluded.entered",
                        params![self.role()?, entry_id, poster_id, crate::now() as i64],
                    )?;
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_state VALUES(?1,?2,?3,?4,?5) ON CONFLICT(role) DO UPDATE SET entry=excluded.entry,poster=excluded.poster,map=excluded.map,play_id=excluded.play_id",
                        params![self.role()?, entry_id, poster_id, map, self.wanted_play_id()?],
                    )?;
                    Ok(0)
                })();
                let result = match result {
                    Ok(code) => code,
                    Err(e) if e.downcast_ref::<super::economy::RuleViolation>().is_some() => {
                        self.invalid()?
                    }
                    Err(e) => return Err(e),
                };
                vec![self.r("SC_ENTER_WANTED", json!({"result":result}))?]
            }
            "CS_WANTED_INSIDE_DATA" => {
                let state = query(
                    self.db()?,
                    "SELECT entry,poster,map,play_id FROM qy_wanted_state WHERE role=?1",
                    [self.role()?],
                )?
                .into_iter()
                .next();
                let Some(state) = state else {
                    return Ok(Some(vec![self.r(
                        "SC_WANTED_INSIDE_DATA",
                        json!({"result":self.catalog().code("ENM_TEXT_WANTED_NOT_IN_WANTED")?}),
                    )?]));
                };
                let entry_id = i(&state, "entry");
                let Some(entry) = self.wanted_entry(entry_id) else {
                    return Ok(Some(vec![
                        self.r("SC_WANTED_INSIDE_DATA", json!({"result":self.invalid()?}))?,
                    ]));
                };
                let router = {
                    let normal = i(entry, "NormalRouteID");
                    if normal > 0 {
                        normal
                    } else {
                        i(entry, "FristRouteID")
                    }
                };
                vec![self.r(
                    "SC_WANTED_INSIDE_DATA",
                    json!({
                        "result":0,
                        "step_data":{"step":1,"status":0,"event_id":0,"award_list":[],"unlimited_num":0},
                        "event_history":[],
                        "reset_point":0,
                        "wanted_id":entry_id,
                        "max_step":0,
                        "router_id":router,
                        "revive_count":0,
                        "npc_list":[],
                        "gem_auto_equip_off":false,
                        "stamina_week_free_remaining":0,
                        "uniq_id":i(&state,"play_id"),
                        "switches":[]
                    }),
                )?]
            }
            "CS_WANTED_LEAVE" => {
                let wanted_id = i(r, "wanted_id");
                let removed = if wanted_id > 0 {
                    self.db()?.execute(
                        "DELETE FROM qy_wanted_state WHERE role=?1 AND (entry=?2 OR poster=?2)",
                        params![self.role()?, wanted_id],
                    )?
                } else {
                    self.db()?
                        .execute("DELETE FROM qy_wanted_state WHERE role=?1", [self.role()?])?
                };
                let result = if removed > 0 {
                    0
                } else {
                    self.catalog().code("ENM_TEXT_WANTED_NOT_IN_WANTED")?
                };
                vec![self.r("SC_WANTED_LEAVE", json!({"result":result}))?]
            }
            "CS_WANTED_WP_SWITCH_QUERY_REQ" => vec![self.r(
                "SC_WANTED_WP_SWITCH_QUERY_RSP",
                json!({"result":0,"switches":[]}),
            )?],
            "CS_WANTED_WP_SWITCH_SET_REQ" => vec![self.r(
                "SC_WANTED_WP_SWITCH_SET_RSP",
                json!({"result":0,"id":i(r,"id"),"value":i(r,"value")}),
            )?],
            "CS_WANTED_CHOOSE_DROP_QUERY_REQ" => {
                let entry = i(r, "entry_id");
                if entry > 0 && self.wanted_entry(entry).is_none() {
                    vec![self.r(
                        "SC_WANTED_CHOOSE_DROP_QUERY_RSP",
                        json!({"result":self.invalid()?,"choose_drops":[]}),
                    )?]
                } else {
                    vec![self.r(
                        "SC_WANTED_CHOOSE_DROP_QUERY_RSP",
                        json!({"result":0,"choose_drops":[]}),
                    )?]
                }
            }
            "CS_WANTED_CHOOSE_DROP_SET_REQ" => {
                let entry = i(r, "entry_id");
                if self.wanted_entry(entry).is_none() {
                    vec![self.r(
                        "SC_WANTED_CHOOSE_DROP_SET_RSP",
                        json!({"result":self.invalid()?}),
                    )?]
                } else {
                    vec![self.r(
                        "SC_WANTED_CHOOSE_DROP_SET_RSP",
                        json!({"result":0,"choose_drop":{"entry_id":entry,"indexes":[]}}),
                    )?]
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(out))
    }
}
