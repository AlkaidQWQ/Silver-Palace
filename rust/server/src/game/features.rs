use super::economy::check;
use super::*;
use std::collections::BTreeSet;

impl Game {
    fn friend_setting(&self, kind: i64) -> Result<i64> {
        let defaults = &self.content.contracts["friend_setting_defaults"];
        let default = defaults[kind.to_string()]
            .as_i64()
            .context("Friend setting default missing")?;
        let b = self.feature_bytes(&format!("friend_setting_{kind}"))?;
        if b.is_empty() {
            return Ok(default);
        }
        ensure!(
            b.len() == 1 && i64::from(b[0]) <= if kind == 6 { 2 } else { 1 },
            "Stored friend setting invalid"
        );
        Ok(i64::from(b[0]))
    }
    pub(super) fn feature_json_vec(&self, key: &str) -> Result<Vec<Value>> {
        let b = self.feature_bytes(key)?;
        if b.is_empty() {
            return Ok(vec![]);
        }
        let parsed: Value = serde_json::from_slice(&b)?;
        Ok(parsed.as_array().cloned().unwrap_or_default())
    }
    fn save_feature_json_vec(&self, key: &str, items: &[Value], cap: usize) -> Result<()> {
        let slice = if items.len() > cap {
            &items[items.len() - cap..]
        } else {
            items
        };
        self.set_feature_bytes(key, &serde_json::to_vec(slice)?)
    }
    fn redpoint_state(&self) -> Result<(Vec<u64>, Vec<Value>)> {
        let key = format!("redpoints_{}", self.role()?);
        let b = self.feature_bytes(&key)?;
        if b.is_empty() {
            return Ok((vec![], vec![]));
        }
        let parsed: Value = serde_json::from_slice(&b)?;
        let statics = parsed["static"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        let dynamics = parsed["dynamic"].as_array().cloned().unwrap_or_default();
        Ok((statics, dynamics))
    }
    pub(super) fn feature_requests(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        let role = self.role()?;
        match name {
            "CS_MAP_GET_ALL_TARGETS" => {
                let targets = self.feature_json_vec(&format!("map_targets_{role}"))?;
                return Ok(Some(vec![self.r(
                    "SC_MAP_GET_ALL_TARGETS",
                    json!({"result": 0, "tracked_target_list": targets}),
                )?]));
            }
            "CS_MAP_TRACK_TARGET" => {
                let map_id = r["map_id"].as_u64().unwrap_or(0);
                let tag_id = r["tag_id"].as_u64().unwrap_or(0);
                let tag_type = r["tag_type"].as_u64().unwrap_or(0);
                let valid = map_id > 0 && tag_id > 0 && tag_type <= u64::from(u32::MAX);
                if valid {
                    let key = format!("map_targets_{role}");
                    let mut list = self.feature_json_vec(&key)?;
                    let entry = json!({"map_id": map_id, "tag_id": tag_id, "tag_type": tag_type});
                    if !list.iter().any(|v| {
                        v["map_id"].as_u64() == Some(map_id)
                            && v["tag_id"].as_u64() == Some(tag_id)
                            && v["tag_type"].as_u64() == Some(tag_type)
                    }) {
                        list.push(entry);
                        self.save_feature_json_vec(&key, &list, 64)?;
                    }
                }
                return Ok(Some(vec![self.r(
                    "SC_MAP_TRACK_TARGET",
                    json!({"result": if valid { 0 } else { self.invalid()? }}),
                )?]));
            }
            "CS_MAP_CANCEL_TRACK_TARGET" => {
                let map_id = r["map_id"].as_u64().unwrap_or(0);
                let tag_id = r["tag_id"].as_u64().unwrap_or(0);
                let tag_type = r["tag_type"].as_u64().unwrap_or(0);
                let key = format!("map_targets_{role}");
                let mut list = self.feature_json_vec(&key)?;
                list.retain(|v| {
                    if tag_id == 0 && tag_type == 0 {
                        v["map_id"].as_u64() != Some(map_id)
                    } else {
                        !(v["map_id"].as_u64() == Some(map_id)
                            && v["tag_id"].as_u64() == Some(tag_id)
                            && v["tag_type"].as_u64() == Some(tag_type))
                    }
                });
                self.save_feature_json_vec(&key, &list, 64)?;
                return Ok(Some(vec![self.r(
                    "SC_MAP_CANCEL_TRACK_TARGET",
                    json!({"result": 0}),
                )?]));
            }
            "CS_INTERACTSTATE_ALL_DATA_REQ" => {
                let states = self.feature_json_vec(&format!("interact_states_{role}"))?;
                return Ok(Some(vec![self.r(
                    "SC_INTERACTSTATE_ALL_DATA_RSP",
                    json!({"interact_states": states}),
                )?]));
            }
            "CS_INTERACTSTATE_UPDATE_REQ" => {
                let entry = &r["interact_state"];
                let kind = entry["type"].as_u64().unwrap_or(0);
                let inst = entry["inst_id"].as_u64().unwrap_or(0);
                let state = entry["state"].as_u64().unwrap_or(0);
                let valid =
                    inst > 0 && kind <= u64::from(u32::MAX) && state <= u64::from(u32::MAX);
                let normalized = json!({"type": kind, "inst_id": inst, "state": state});
                if valid {
                    let key = format!("interact_states_{role}");
                    let mut list = self.feature_json_vec(&key)?;
                    if let Some(existing) = list.iter_mut().find(|v| {
                        v["type"].as_u64() == Some(kind) && v["inst_id"].as_u64() == Some(inst)
                    }) {
                        *existing = normalized.clone();
                    } else {
                        list.push(normalized.clone());
                    }
                    self.save_feature_json_vec(&key, &list, 2048)?;
                }
                return Ok(Some(vec![self.r(
                    "SC_INTERACTSTATE_UPDATE_RSP",
                    json!({"result": if valid { 0 } else { self.invalid()? }, "interact_state": normalized}),
                )?]));
            }
            "CS_INTERACTSTATE_DEL_REQ" => {
                let kind = r["type"].as_u64().unwrap_or(0);
                let inst = r["inst_id"].as_u64().unwrap_or(0);
                let key = format!("interact_states_{role}");
                let mut list = self.feature_json_vec(&key)?;
                list.retain(|v| {
                    !(v["type"].as_u64() == Some(kind) && v["inst_id"].as_u64() == Some(inst))
                });
                self.save_feature_json_vec(&key, &list, 2048)?;
                return Ok(Some(vec![self.r(
                    "SC_INTERACTSTATE_DEL_RSP",
                    json!({"result": 0, "type": kind, "inst_id": inst}),
                )?]));
            }
            "CS_NPC_INTERACT_RECORD_GET_DATA" => {
                let records = self.feature_json_vec(&format!("npc_interact_records_{role}"))?;
                return Ok(Some(vec![self.r(
                    "SC_NPC_INTERACT_RECORD_GET_DATA",
                    json!({"result": 0, "records": records}),
                )?]));
            }
            "CS_NPC_INTERACT_RECORD_TRIGGER" => {
                let rec = &r["record"];
                let npc_id = rec["npc_id"].as_u64().unwrap_or(0);
                let state = i(rec, "interact_state");
                let valid = npc_id > 0 && matches!(state, 1 | 2);
                let normalized = json!({"npc_id": npc_id, "interact_state": state});
                if valid {
                    let key = format!("npc_interact_records_{role}");
                    let mut list = self.feature_json_vec(&key)?;
                    if let Some(existing) = list
                        .iter_mut()
                        .find(|v| v["npc_id"].as_u64() == Some(npc_id))
                    {
                        *existing = normalized.clone();
                    } else {
                        list.push(normalized.clone());
                    }
                    self.save_feature_json_vec(&key, &list, 2048)?;
                }
                return Ok(Some(vec![self.r(
                    "SC_NPC_INTERACT_RECORD_TRIGGER",
                    json!({"result": if valid { 0 } else { self.invalid()? }, "record": normalized}),
                )?]));
            }
            "CS_CHARACTER_GUIDE_BOOK_REQ" => {
                let char_bytes = self.feature_bytes(&format!("guide_book_char_{role}"))?;
                let character_id = if char_bytes.is_empty() {
                    self.protagonist()?.0
                } else {
                    std::str::from_utf8(&char_bytes)?.parse::<i64>()?
                };
                let mat_bytes = self.feature_bytes(&format!("guide_book_mat_switch_{role}"))?;
                let material_switch_state = mat_bytes.first().copied() == Some(1);
                return Ok(Some(vec![self.r(
                    "SC_CHARACTER_GUIDE_BOOK_RSP",
                    json!({
                        "result": 0,
                        "character_id": character_id,
                        "material_switch_state": material_switch_state
                    }),
                )?]));
            }
            "CS_CHANGE_GUIDING_CHARACTER_REQ" => {
                let cid = i(r, "character_id");
                let valid = cid == 0
                    || self
                        .content
                        .row("catalog", "p_charactertable", cid)
                        .is_some();
                if valid {
                    self.set_feature_bytes(
                        &format!("guide_book_char_{role}"),
                        cid.to_string().as_bytes(),
                    )?;
                }
                return Ok(Some(vec![self.r(
                    "SC_CHANGE_GUIDING_CHARACTER_RSP",
                    json!({"result": if valid { 0 } else { self.invalid()? }, "character_id": cid}),
                )?]));
            }
            "CS_CHANGE_MATERIAL_SWITCH_REQ" => {
                let state = flag(r, "material_switch_state");
                self.set_feature_bytes(
                    &format!("guide_book_mat_switch_{role}"),
                    &[u8::from(state)],
                )?;
                return Ok(Some(vec![self.r(
                    "SC_CHANGE_MATERIAL_SWITCH_RSP",
                    json!({"result": 0, "material_switch_state": state}),
                )?]));
            }
            "CS_FAVORITE_GAMEPLAY_FULL_REQ" => {
                let list = self.feature_json_vec(&format!("favorite_gameplay_{role}"))?;
                let ids: Vec<u64> = list.iter().filter_map(Value::as_u64).collect();
                return Ok(Some(vec![self.r(
                    "SC_FAVORITE_GAMEPLAY_FULL_RSP",
                    json!({"result": 0, "favorite_ids": ids}),
                )?]));
            }
            "CS_FAVORITE_GAMEPLAY_CHANGE_REQ" => {
                let entry_id = r["entry_id"].as_u64().unwrap_or(0);
                let is_add = flag(r, "is_add");
                let valid = entry_id > 0 && entry_id <= u64::from(u32::MAX);
                if valid {
                    let key = format!("favorite_gameplay_{role}");
                    let mut set: BTreeSet<u64> = self
                        .feature_json_vec(&key)?
                        .iter()
                        .filter_map(Value::as_u64)
                        .collect();
                    if is_add {
                        if set.len() < 256 {
                            set.insert(entry_id);
                        }
                    } else {
                        set.remove(&entry_id);
                    }
                    let encoded: Vec<Value> = set.into_iter().map(|id| json!(id)).collect();
                    self.save_feature_json_vec(&key, &encoded, 256)?;
                }
                return Ok(Some(vec![self.r(
                    "SC_FAVORITE_GAMEPLAY_CHANGE_RSP",
                    json!({
                        "result": if valid { 0 } else { self.invalid()? },
                        "entry_id": entry_id,
                        "is_add": is_add
                    }),
                )?]));
            }
            "CS_URBAN_MEMORY_GET_TRACK_REQ" => {
                let b = self.feature_bytes(&format!("urban_memory_track_{role}"))?;
                let tracked = if b.is_empty() {
                    0u64
                } else {
                    std::str::from_utf8(&b)?.parse::<u64>()?
                };
                return Ok(Some(vec![self.r(
                    "SC_URBAN_MEMORY_GET_TRACK_RSP",
                    json!({"result": 0, "tracked_core_collection_id": tracked}),
                )?]));
            }
            "CS_URBAN_MEMORY_SET_TRACK_REQ" => {
                let tracked = r["tracked_core_collection_id"].as_u64().unwrap_or(0);
                self.set_feature_bytes(
                    &format!("urban_memory_track_{role}"),
                    tracked.to_string().as_bytes(),
                )?;
                return Ok(Some(vec![self.r(
                    "SC_URBAN_MEMORY_SET_TRACK_RSP",
                    json!({"result": 0, "tracked_core_collection_id": tracked}),
                )?]));
            }
            "CS_REQ_REDPOINT_LIST" => {
                let (statics, dynamics) = self.redpoint_state()?;
                return Ok(Some(vec![self.r(
                    "SC_RES_REDPOINT_LIST",
                    json!({
                        "result": 0,
                        "static_red_point_list": statics,
                        "dynamic_red_point_list": dynamics
                    }),
                )?]));
            }
            "CS_REQ_REDPOINT_MARKREAD" => {
                let (mut statics, mut dynamics) = self.redpoint_state()?;
                let new_static: Vec<u64> = rows(r, "mark_static_read_list")
                    .iter()
                    .filter_map(Value::as_u64)
                    .filter(|v| *v <= u64::from(u32::MAX))
                    .collect();
                let mut static_set: BTreeSet<u64> = statics.drain(..).collect();
                for id in &new_static {
                    if static_set.len() < 2048 {
                        static_set.insert(*id);
                    }
                }
                statics = static_set.into_iter().collect();

                let new_dynamic = rows(r, "mark_dynamic_read_list");
                let mut updated_dynamic = Vec::new();
                for d in new_dynamic.iter().take(64) {
                    let rp_id = d["red_point_id"].as_u64().unwrap_or(0);
                    if rp_id == 0 || rp_id > u64::from(u32::MAX) {
                        continue;
                    }
                    let incoming_biz: Vec<u64> = rows(d, "bussiness_ids")
                        .iter()
                        .filter_map(Value::as_u64)
                        .take(256)
                        .collect();
                    if let Some(existing) = dynamics
                        .iter_mut()
                        .find(|v| v["red_point_id"].as_u64() == Some(rp_id))
                    {
                        let mut biz: BTreeSet<u64> = rows(existing, "bussiness_ids")
                            .iter()
                            .filter_map(Value::as_u64)
                            .collect();
                        for bid in &incoming_biz {
                            if biz.len() < 256 {
                                biz.insert(*bid);
                            }
                        }
                        existing["bussiness_ids"] = json!(biz.into_iter().collect::<Vec<_>>());
                    } else if dynamics.len() < 512 {
                        let biz: BTreeSet<u64> = incoming_biz.iter().copied().collect();
                        dynamics.push(json!({
                            "red_point_id": rp_id,
                            "bussiness_ids": biz.into_iter().collect::<Vec<_>>()
                        }));
                    }
                    updated_dynamic.push(json!({
                        "red_point_id": rp_id,
                        "bussiness_ids": incoming_biz
                    }));
                }
                self.set_feature_bytes(
                    &format!("redpoints_{role}"),
                    &serde_json::to_vec(&json!({"static": statics, "dynamic": dynamics}))?,
                )?;
                return Ok(Some(vec![self.r(
                    "SC_RES_REDPOINT_MARKREAD",
                    json!({
                        "result": 0,
                        "updated_static_read_list": new_static,
                        "updated_dynamic_read_list": updated_dynamic
                    }),
                )?]));
            }
            "CS_BLACKBOARD_QUERY_REQ" => {
                let group_id = r["group_id"].as_u64().unwrap_or(0);
                let chars = self.feature_json_vec(&format!("blackboard_{role}_{group_id}"))?;
                return Ok(Some(vec![self.r(
                    "SC_BLACKBOARD_QUERY_RSP",
                    json!({"result": 0, "group_id": group_id, "chars": chars}),
                )?]));
            }
            "CS_BLACKBOARD_UPDATE_REQ" => {
                let group_id = r["group_id"].as_u64().unwrap_or(0);
                let incoming = rows(r, "chars");
                let valid = group_id <= u64::from(u32::MAX) && incoming.len() <= 64;
                if valid {
                    let key = format!("blackboard_{role}_{group_id}");
                    let mut stored = self.feature_json_vec(&key)?;
                    for ch in incoming {
                        let uid = ch["char_uid"].as_u64().unwrap_or(0);
                        let entries = rows(ch, "entries");
                        if entries.len() > 128 {
                            continue;
                        }
                        let mut clean_entries = Vec::new();
                        for e in entries {
                            let k = blob(&e["key"])?;
                            if k.is_empty() || k.len() > 256 {
                                continue;
                            }
                            let val = e["value"].as_f64().unwrap_or(0.0);
                            if val.is_finite() {
                                clean_entries.push(json!({"key": k, "value": val}));
                            }
                        }
                        if let Some(existing) = stored
                            .iter_mut()
                            .find(|c| c["char_uid"].as_u64() == Some(uid))
                        {
                            let mut merged = rows(existing, "entries").to_vec();
                            for ne in clean_entries {
                                if let Some(slot) = merged.iter_mut().find(|oe| oe["key"] == ne["key"]) {
                                    *slot = ne;
                                } else if merged.len() < 128 {
                                    merged.push(ne);
                                }
                            }
                            existing["entries"] = json!(merged);
                        } else if stored.len() < 64 {
                            stored.push(json!({"char_uid": uid, "entries": clean_entries}));
                        }
                    }
                    self.save_feature_json_vec(&key, &stored, 64)?;
                }
                return Ok(Some(vec![self.r(
                    "SC_BLACKBOARD_UPDATE_RSP",
                    json!({"result": if valid { 0 } else { self.invalid()? }}),
                )?]));
            }
            "CS_HOUSE_BUTLER_INFO_REQ" => {
                let house_id = i(r, "house_id");
                return Ok(Some(vec![self.r(
                    "SC_HOUSE_BUTLER_INFO_RSP",
                    json!({"result": 0, "house_id": house_id, "skill_list": [], "pending_list": []}),
                )?]));
            }
            "CS_REQ_UNLOCKED_WIND_ROADS" => {
                let roads = self.feature_json_vec(&format!("wind_roads_{role}"))?;
                return Ok(Some(vec![self.r(
                    "SC_RES_UNLOCKED_WIND_ROADS",
                    json!({"result": 0, "wind_roads": roads}),
                )?]));
            }
            "CS_REQ_UNLOCK_WIND_ROAD_BY_COST" => {
                let wid = r["wind_road_id"].as_u64().unwrap_or(0);
                let valid = wid > 0;
                let mut out = Vec::new();
                if valid {
                    let key = format!("wind_roads_{role}");
                    let mut list = self.feature_json_vec(&key)?;
                    let sub = self.map as u64;
                    if let Some(entry) = list
                        .iter_mut()
                        .find(|e| e["sub_region_id"].as_u64() == Some(sub))
                    {
                        let mut ids: Vec<u64> = entry["wind_road_id"]
                            .as_array()
                            .map(|a| a.iter().filter_map(Value::as_u64).collect())
                            .unwrap_or_default();
                        if !ids.contains(&wid) {
                            ids.push(wid);
                            ids.sort_unstable();
                            entry["wind_road_id"] = json!(ids);
                        }
                    } else {
                        list.push(json!({"sub_region_id": sub, "wind_road_id": [wid]}));
                    }
                    self.save_feature_json_vec(&key, &list, 128)?;
                    out.push(self.r(
                        "SC_RES_UNLOCK_WIND_ROAD_BY_COST",
                        json!({"result": 0, "wind_road_id": wid}),
                    )?);
                    out.push(self.r(
                        "SC_UNLOCK_WIND_ROAD_NTF",
                        json!({"wind_road_data": {"sub_region_id": sub, "wind_road_id": [wid]}}),
                    )?);
                } else {
                    out.push(self.r(
                        "SC_RES_UNLOCK_WIND_ROAD_BY_COST",
                        json!({"result": self.invalid()?, "wind_road_id": wid}),
                    )?);
                }
                return Ok(Some(out));
            }
            _ => {}
        }
        if let Some(read) = self.content.contracts["reads"].get(name) {
            let pair = read.as_array().context("Read contract invalid")?;
            ensure!(pair.len() == 2, "Read contract arity invalid");
            let response = pair[0].as_str().context("Read response missing")?;
            return Ok(Some(vec![self.r(response, pair[1].clone())?]));
        }
        if name == "CS_LIMIT_GROUP_REQ" {
            return Ok(Some(vec![
                self.r("SC_LIMIT_GROUP_RES", json!({"result":0}))?,
            ]));
        }
        let Some(response) = self.content.contracts["pairs"][name].as_str() else {
            return Ok(None);
        };
        let descriptor = &self.catalog().messages[self
            .catalog()
            .command_type(self.catalog().ids[response])?
            .trim_start_matches('.')];
        let mut v = json!({});
        for key in ["result", "ret"] {
            if descriptor.field.iter().any(|f| f.name() == key) {
                v[key] = json!(0);
            }
        }
        match response {
            "SC_SET_LANGUAGE_RSP" => {
                let language = blob(&r["language"])?;
                check(language.len() <= 4096, "Language preference exceeds bound")?;
                self.set_feature_bytes("language", &language)?;
                v["language"] = json!(language);
            }
            "SC_BIG_MONTH_CARD_PERIOD_RSP" => v["period"] = json!({}),
            "SC_BLINDBOX_ACTIVITY_DATA_RSP" => v["info"] = json!({}),
            "SC_WANTED_GEM_CHAIN_RSP" => v["gem_chain"] = json!({}),
            "SC_FRIEND_SETTING_LIST_RSP" => {
                let mut settings = Vec::new();
                for key in self.content.contracts["friend_setting_defaults"]
                    .as_object()
                    .context("Friend defaults missing")?
                    .keys()
                {
                    let kind = key.parse::<i64>()?;
                    settings.push(json!({"setting_type":kind,"value":self.friend_setting(kind)?}));
                }
                v["setting_list"] = json!(settings);
            }
            "SC_FRIEND_UPDATE_SETTING_RSP" => {
                let kind = i(r, "setting_type");
                let value = i(r, "value");
                if self.content.contracts["friend_setting_defaults"]
                    .get(kind.to_string())
                    .is_none()
                {
                    v["result"] = json!(
                        self.catalog()
                            .code("ENM_TEXT_FRIEND_SETTING_TYPE_INVALID")?
                    );
                } else {
                    if !(0..=if kind == 6 { 2 } else { 1 }).contains(&value) {
                        v["result"] = json!(self.invalid()?);
                    } else {
                        self.set_feature_bytes(&format!("friend_setting_{kind}"), &[value as u8])?;
                    }
                    v["setting_data"] =
                        json!({"setting_type":kind,"value":self.friend_setting(kind)?});
                }
            }
            _ => {}
        }
        Ok(Some(vec![self.r(response, v)?]))
    }
}
