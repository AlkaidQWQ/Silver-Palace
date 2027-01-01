use super::economy::{check, numbers};
use super::*;
use rusqlite::params;
impl Game {
    pub(super) fn has_unlock(&self, kind: &str, id: i64) -> Result<bool> {
        Ok(!query(
            self.db()?,
            "SELECT 1 AS present FROM qy_unlock WHERE role=?1 AND kind=?2 AND id=?3",
            params![self.role()?, kind, id],
        )?
        .is_empty())
    }
    pub(super) fn unlock(&self, kind: &str, id: i64) -> Result<bool> {
        Ok(self.db()?.execute(
            "INSERT OR IGNORE INTO qy_unlock VALUES(?1,?2,?3)",
            params![self.role()?, kind, id],
        )? == 1)
    }
    pub(super) fn exchange(
        &self,
        costs: &[(i64, i64)],
        rewards: &[(i64, i64)],
        source: &str,
        reason: i32,
    ) -> Result<Vec<Envelope>> {
        check(
            costs.len() <= 128 && rewards.len() <= 128,
            "Exchange exceeds bound",
        )?;
        self.economic_tx(|| {
            let mut out = Vec::new();
            for &(item, count) in costs {
                self.spend(item, count, source, reason, &mut out)?;
            }
            out.extend(self.grant_assets(rewards, source, reason)?);
            self.batch(out)
        })
    }
    pub(super) fn event_progress(&self, kind: i64, args: &[Value]) -> Result<Option<i64>> {
        let e = &self.content.systems["enums"]["GlobalEventSub"];
        let matches = |name: &str| e[name].as_i64() == Some(kind);
        let parse_id = |v: &Value| {
            v.as_str().and_then(|s| {
                if !s.is_empty() && s.len() <= 15 && s.bytes().all(|b| b.is_ascii_digit()) {
                    s.parse::<i64>().ok()
                } else {
                    None
                }
            })
        };
        let ids: Option<Vec<i64>> = args.iter().map(parse_id).collect();
        let first = if args.len() == 1 {
            parse_id(&args[0])
        } else {
            None
        };
        if matches("GES_PlayerLv") {
            return Ok(Some(i(&self.level()?, "team_level")));
        }
        if matches("GES_WorldLv") {
            return Ok(Some(i(&self.level()?, "world_level_max")));
        }
        if matches("GES_PlayerLogin") || (matches("GES_PlayerLoginDays") && args.is_empty()) {
            return Ok(Some(1));
        }
        if matches("GES_UnlockFeature")
            && let Some(ref list) = ids
            && !list.is_empty()
            && list.iter().all(|id| *id > 0)
        {
            let mut unlocked = 0i64;
            for &id in list {
                if self.has_unlock("feature", id)? {
                    unlocked += 1;
                }
            }
            return Ok(Some(unlocked));
        }
        if matches("GES_DungeonCount") {
            let filter: Option<HashSet<i64>> = if args.is_empty() {
                None
            } else if let Some(ref list) = ids {
                if list.len() == 1 && list[0] == 0 {
                    None
                } else if list.iter().all(|id| *id > 0) {
                    Some(list.iter().copied().collect())
                } else {
                    return Ok(None);
                }
            } else {
                return Ok(None);
            };
            let rows = query(
                self.db()?,
                "SELECT dungeon,count FROM qy_dungeon_finish WHERE role=?1",
                [self.role()?],
            )?;
            let total: i64 = rows
                .iter()
                .filter(|r| {
                    filter
                        .as_ref()
                        .is_none_or(|set| set.contains(&i(r, "dungeon")))
                })
                .map(|r| i(r, "count").max(0))
                .sum();
            return Ok(Some(total));
        }
        if matches("GES_WantedPosterFinish") {
            let filter: Option<HashSet<i64>> = if args.is_empty() {
                None
            } else if let Some(ref list) = ids {
                if list.len() == 1 && list[0] == 0 {
                    None
                } else if list.iter().all(|id| *id > 0) {
                    Some(list.iter().copied().collect())
                } else {
                    return Ok(None);
                }
            } else {
                return Ok(None);
            };
            let rows = query(
                self.db()?,
                "SELECT entry,count FROM qy_wanted_entry WHERE role=?1",
                [self.role()?],
            )?;
            let total: i64 = rows
                .iter()
                .filter(|r| {
                    filter
                        .as_ref()
                        .is_none_or(|set| set.contains(&i(r, "entry")))
                })
                .map(|r| i(r, "count").max(0))
                .sum();
            return Ok(Some(total));
        }
        if let Some(id) = first {
            if matches("GES_DungeonTypeCount") && id > 0 {
                let rows = query(
                    self.db()?,
                    "SELECT dungeon,count FROM qy_dungeon_finish WHERE role=?1",
                    [self.role()?],
                )?;
                let total: i64 = rows
                    .iter()
                    .filter(|r| {
                        self.content
                            .row("dungeons", "p_repeatabledungeonstable", i(r, "dungeon"))
                            .is_some_and(|d| i(d, "DungeonTypeID") == id)
                    })
                    .map(|r| i(r, "count").max(0))
                    .sum();
                return Ok(Some(total));
            }
            if matches("GES_AbyssHighestLayer") && id > 0 {
                return Ok(Some(self.db()?.query_row(
                    "SELECT COALESCE(MAX(layer),0) FROM qy_abyss_clear WHERE role=?1 AND abyss=?2 AND passed=1",
                    params![self.role()?, id],
                    |r| r.get(0),
                )?));
            }
            if matches("GES_AbyssTotalStar") && id > 0 {
                return Ok(Some(self.db()?.query_row(
                    "SELECT COALESCE(SUM(star),0) FROM qy_abyss_clear WHERE role=?1 AND abyss=?2",
                    params![self.role()?, id],
                    |r| r.get(0),
                )?));
            }
            if matches("GES_AffinityLevelCharCount") && id > 0 {
                let mut count = 0i64;
                for row in query(
                    self.db()?,
                    "SELECT data FROM qy_affinity WHERE role=?1",
                    [self.role()?],
                )? {
                    let info = self
                        .catalog()
                        .decode("msg.AffinityInfo", &blob(&row["data"])?)?;
                    if i(&info, "level") >= id {
                        count += 1;
                    }
                }
                return Ok(Some(count));
            }
            if matches("GES_GuideGroup") {
                if !self.content.guide_steps.contains_key(&id) {
                    return Ok(None);
                }
                return Ok(Some(i64::from(
                    !query(
                        self.db()?,
                        "SELECT 1 AS present FROM qy_guide_state WHERE role=?1 AND guide=?2 AND completed!=0",
                        params![self.role()?, id],
                    )?
                    .is_empty(),
                )));
            }
            if matches("GES_Guide") {
                let matching: Vec<i64> = self
                    .content
                    .guide_steps
                    .iter()
                    .filter(|(_, steps)| steps.contains(&id))
                    .map(|(&guide, _)| guide)
                    .collect();
                if matching.is_empty() {
                    return Ok(None);
                }
                let completed: HashSet<i64> = query(
                    self.db()?,
                    "SELECT guide FROM qy_guide_state WHERE role=?1 AND completed!=0",
                    [self.role()?],
                )?
                .iter()
                .map(|r| i(r, "guide"))
                .collect();
                return Ok(Some(i64::from(
                    matching.iter().any(|g| completed.contains(g)),
                )));
            }
            if matches("GES_WorldSkillNodeLevel") {
                if let Some(level_row) = self
                    .content
                    .row("menus", "p_worldskilltreenodeleveltable", id)
                {
                    let node = i(level_row, "NodeID");
                    let required = i(level_row, "Level");
                    let current = query(
                        self.db()?,
                        "SELECT level FROM qy_world_skill_node WHERE role=?1 AND node=?2",
                        params![self.role()?, node],
                    )?
                    .first()
                    .map_or(0, |r| i(r, "level"));
                    return Ok(Some(i64::from(current >= required)));
                }
                if self
                    .content
                    .row("menus", "p_worldskilltreenodetable", id)
                    .is_some()
                {
                    return Ok(Some(
                        query(
                            self.db()?,
                            "SELECT level FROM qy_world_skill_node WHERE role=?1 AND node=?2",
                            params![self.role()?, id],
                        )?
                        .first()
                        .map_or(0, |r| i(r, "level")),
                    ));
                }
            }
            if matches("GES_VehicleSkin") && id > 0 {
                return Ok(Some(i64::from(self.has_unlock("vehicle_skin", id)?)));
            }
            if (matches("GES_RoleLvUp") || matches("GES_MotiveLvUp")) && id > 0 {
                return Ok(Some(
                    if matches("GES_RoleLvUp") {
                        self.characters()?
                    } else {
                        self.instances(false)?
                    }
                    .iter()
                    .filter(|r| i(r, "level") >= id)
                    .count() as i64,
                ));
            }
            if matches("GES_TeleportPoint") {
                let unlocked = self.has_unlock("teleport", id)?
                    || !query(
                        self.db()?,
                        "SELECT 1 AS present FROM qy_savepoint WHERE role=?1 AND id=?2",
                        params![self.role()?, id],
                    )?
                    .is_empty();
                return Ok(Some(i64::from(unlocked)));
            }
            if matches("GES_RookieGuideStart") || matches("GES_RookieGuideComplete") {
                if !self.content.guide_steps.contains_key(&id) {
                    return Ok(None);
                }
                let s = query(
                    self.db()?,
                    "SELECT started,completed FROM qy_guide_state WHERE role=?1 AND guide=?2",
                    params![self.role()?, id],
                )?;
                return Ok(Some(i64::from(s.first().is_some_and(|r| {
                    i(r, "completed") != 0
                        || !matches("GES_RookieGuideComplete") && i(r, "started") != 0
                }))));
            }
            if matches("GES_HasCharacter") {
                return Ok(Some(i64::from(
                    self.characters()?
                        .iter()
                        .any(|r| i(r, "character_id") == id),
                )));
            }
            if matches("GES_Task") {
                let tasks: Vec<_> = self
                    .content
                    .tasks
                    .keys()
                    .filter(|(_, t)| *t == id)
                    .collect();
                if tasks.len() == 1 {
                    return Ok(Some(i64::from(
                        self.quest(tasks[0].0, id)?
                            .is_some_and(|(_, finished)| finished),
                    )));
                }
            }
            if matches("GES_TaskStep") || matches("GES_AcceptTaskStep") {
                let definitions: Vec<_> = self
                    .content
                    .steps
                    .iter()
                    .filter(|((_, s), _)| *s == id)
                    .collect();
                if definitions.len() == 1 {
                    let (&(k, _), d) = definitions[0];
                    let task = i(d, "origin_task_id");
                    let Some((state, finished)) = self.quest(k, task)? else {
                        return Ok(Some(0));
                    };
                    if finished {
                        return Ok(Some(1));
                    }
                    let steps = numbers(
                        self.content
                            .tasks
                            .get(&(k, task))
                            .context("Quest definition missing")?,
                        "steps",
                    );
                    if let (Some(current), Some(requested)) = (
                        steps
                            .iter()
                            .position(|s| *s == i(&state["current_step"], "step_id")),
                        steps.iter().position(|s| *s == id),
                    ) {
                        return Ok(Some(i64::from(if matches("GES_AcceptTaskStep") {
                            current >= requested
                        } else {
                            current > requested
                        })));
                    }
                }
            }
        }
        if matches("GES_VehicleSkin") && args.is_empty() {
            return Ok(Some(self.unlocks("vehicle_skin")?.len() as i64));
        }
        if matches("GES_AccumulativedTeleportPoint") && args.is_empty() {
            let teleports = self.unlocks("teleport")?.len() as i64;
            let savepoints: i64 = self.db()?.query_row(
                "SELECT COUNT(*) FROM qy_savepoint WHERE role=?1",
                [self.role()?],
                |r| r.get(0),
            )?;
            return Ok(Some(teleports.max(savepoints)));
        }
        let parse_csv = |v: &Value| -> Option<Vec<i64>> {
            let text = v.as_str()?;
            if text.is_empty() {
                return Some(Vec::new());
            }
            text.split(',')
                .map(|part| {
                    let s = part.trim();
                    if !s.is_empty() && s.len() <= 15 && s.bytes().all(|b| b.is_ascii_digit()) {
                        s.parse::<i64>().ok()
                    } else {
                        None
                    }
                })
                .collect()
        };
        let role = self.role()?;
        if matches("GES_StaminaCost") && args.is_empty() {
            let spent = std::str::from_utf8(&self.feature_bytes(&format!("stamina_spent_{role}"))?)
                .ok()
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            return Ok(Some(spent));
        }
        if matches("GES_Compose") && args.is_empty() {
            let count: i64 = self.db()?.query_row(
                "SELECT COALESCE(SUM(delta),0) FROM qy_asset_audit WHERE role=?1 AND source LIKE 'compose:%' AND delta>0",
                [role],
                |r| r.get(0),
            )?;
            return Ok(Some(count));
        }
        if matches("GES_FirstCharacterBreakLevelUp") && args.is_empty() {
            let max_break: i64 = self.db()?.query_row(
                "SELECT COALESCE(MAX(g.break_level),0) FROM qy_character_growth g JOIN qy_character c ON c.instance=g.instance WHERE c.role=?1",
                [role],
                |r| r.get(0),
            )?;
            return Ok(Some(max_break));
        }
        if matches("GES_FirstMotiveLevelUp") && args.is_empty() {
            let max_lv = self
                .instances(false)?
                .iter()
                .map(|m| i(m, "level"))
                .max()
                .unwrap_or(0);
            return Ok(Some(max_lv));
        }
        if matches("GES_FirstMotiveBreakLevelUp") {
            let max_break = self
                .instances(false)?
                .iter()
                .map(|m| i(m, "break_level"))
                .max()
                .unwrap_or(0);
            return Ok(Some(max_break));
        }
        if matches("GES_FirstTalentLevelUp") {
            let upgraded: i64 = self.db()?.query_row(
                "SELECT COUNT(*) FROM qy_talent t JOIN qy_character c ON c.instance=t.instance WHERE c.role=?1 AND t.level>0",
                [role],
                |r| r.get(0),
            )?;
            return Ok(Some(i64::from(upgraded > 0)));
        }
        if matches("GES_ActiveConstellationCount") {
            let max_pts: i64 = self.db()?.query_row(
                "SELECT COALESCE(MAX(cnt),0) FROM (SELECT COUNT(*) AS cnt FROM qy_constellation k JOIN qy_character c ON c.instance=k.instance WHERE c.role=?1 GROUP BY k.instance)",
                [role],
                |r| r.get(0),
            )?;
            return Ok(Some(max_pts));
        }
        if matches("GES_InteriorCollectFurniture") {
            let count: i64 = self.db()?.query_row(
                "SELECT COUNT(*) FROM qy_furniture WHERE role=?1 AND count>0",
                [role],
                |r| r.get(0),
            )?;
            return Ok(Some(count));
        }
        if matches("GES_AffinityMemoirCount") && args.is_empty() {
            let count: i64 = self.db()?.query_row(
                "SELECT COUNT(*) FROM qy_affinity_memoir WHERE role=?1",
                [role],
                |r| r.get(0),
            )?;
            return Ok(Some(count));
        }
        if (matches("GES_AffinityGiftCount")
            || matches("GES_AffinityAssistantPosCount")
            || matches("GES_AffinityCoupleActionCount"))
            && args.is_empty()
        {
            let mut gifts = 0i64;
            let mut assistants = 0i64;
            let mut couples = 0i64;
            for row in query(
                self.db()?,
                "SELECT data FROM qy_affinity WHERE role=?1",
                [role],
            )? {
                let info = self
                    .catalog()
                    .decode("msg.AffinityInfo", &blob(&row["data"])?)?;
                gifts = gifts.saturating_add(i(&info, "total_gift_count"));
                if i(&info, "assistant_pos") > 0 {
                    assistants += 1;
                }
                if let Some(red) = info.get("red_point_info") {
                    couples = couples
                        .saturating_add(numbers(red, "completed_couple_action_ids").len() as i64);
                }
            }
            return Ok(Some(if matches("GES_AffinityGiftCount") {
                gifts
            } else if matches("GES_AffinityAssistantPosCount") {
                assistants
            } else {
                couples
            }));
        }
        if matches("GES_UnlockSubRegionTeleportPoint")
            && let Some(ref list) = ids
            && !list.is_empty()
        {
            let mut count = 0i64;
            for &tp in list {
                if self.has_unlock("teleport", tp)? {
                    count += 1;
                }
            }
            return Ok(Some(count));
        }
        if matches("GES_FinishTaskCount")
            && let Some(ref list) = ids
            && !list.is_empty()
        {
            let finished: HashSet<i64> = query(
                self.db()?,
                "SELECT task FROM offline_quest WHERE role=?1 AND finished=1",
                [role],
            )?
            .iter()
            .map(|r| i(r, "task"))
            .collect();
            let count = list.iter().filter(|t| finished.contains(t)).count() as i64;
            return Ok(Some(count));
        }
        if matches("GES_AddCharacterRare")
            && args.len() == 2
            && let (Some(rare), Some(excluded)) = (parse_id(&args[0]), parse_csv(&args[1]))
        {
            let exclude_set: HashSet<i64> = excluded.into_iter().collect();
            let count = self
                .characters()?
                .iter()
                .filter(|c| {
                    let cid = i(c, "character_id");
                    !exclude_set.contains(&cid)
                        && (rare == 0
                            || self
                                .content
                                .row("catalog", "p_charactertable", cid)
                                .is_some_and(|d| i(d, "Rare_Type") >= rare))
                })
                .count() as i64;
            return Ok(Some(count));
        }
        if matches("GES_CollectSubRegionBox")
            && args.len() == 2
            && let (Some(templates), Some(blocks)) = (parse_csv(&args[0]), parse_csv(&args[1]))
        {
            let tpl_set: HashSet<i64> = templates.into_iter().collect();
            let blk_set: HashSet<i64> = blocks.into_iter().collect();
            let collected = query(
                self.db()?,
                "SELECT uniq_id FROM qy_collection WHERE role=?1 AND status>=2",
                [role],
            )?;
            let count = collected
                .iter()
                .filter(|r| {
                    self.content
                        .row("collection", "p_worldcollectobjtable", i(r, "uniq_id"))
                        .is_some_and(|obj| {
                            tpl_set.contains(&i(obj, "TemplateID"))
                                && blk_set.contains(&i(obj, "BlockID"))
                        })
                })
                .count() as i64;
            return Ok(Some(count));
        }
        if matches("GES_CaseEnding")
            && let Some(ref list) = ids
            && list.len() >= 2
        {
            let case_id = list[0];
            for &stage in &list[1..] {
                if self.case_finished_stage(case_id, stage).unwrap_or(false) {
                    return Ok(Some(1));
                }
            }
            return Ok(Some(0));
        }
        if let Some(id) = first {
            if matches("GES_AddMotiveRare") && id > 0 {
                let count = self
                    .instances(false)?
                    .iter()
                    .filter(|m| {
                        self.content
                            .row("economy", "p_motivetable", i(m, "motive_id"))
                            .is_some_and(|d| i(d, "Rare") >= id)
                    })
                    .count() as i64;
                return Ok(Some(count));
            }
            if matches("GES_TalentCount") && id > 0 {
                let mut count = 0i64;
                for c in self.characters()? {
                    let upgrades: i64 = self.db()?.query_row(
                        "SELECT COALESCE(SUM(level),0) FROM qy_talent WHERE instance=?1",
                        [i(&c, "inst_id")],
                        |r| r.get(0),
                    )?;
                    let effective = if id > 49 && upgrades >= 49 {
                        upgrades + 4
                    } else {
                        upgrades
                    };
                    if effective >= id {
                        count += 1;
                    }
                }
                return Ok(Some(count));
            }
            if matches("GES_CaseBack") && id > 0 {
                return Ok(Some(i64::from(self.has_unlock("case_back", id)?)));
            }
            if (matches("GES_GainMainEquip") || matches("GES_GainSubEquip")) && id >= 0 {
                let table = if matches("GES_GainMainEquip") {
                    "p_mainequipmenttable"
                } else {
                    "p_subequipmenttable"
                };
                let count = self
                    .instances(true)?
                    .iter()
                    .filter(|e| {
                        let tid = i(e, "tid");
                        self.content.row("economy", table, tid).is_some()
                            && self
                                .content
                                .item(tid)
                                .is_some_and(|d| i(d, "Rare") >= id)
                    })
                    .count() as i64;
                return Ok(Some(count));
            }
            if matches("GES_AddItemCount") && id > 0 {
                let owned = self.owned(id).unwrap_or(0);
                let gained: i64 = self.db()?.query_row(
                    "SELECT COALESCE(SUM(delta),0) FROM qy_asset_audit WHERE role=?1 AND item=?2 AND delta>0",
                    params![role, id],
                    |r| r.get(0),
                )?;
                return Ok(Some(owned.max(gained)));
            }
            if matches("GES_AddItemShowType") && id > 0 {
                let mut count = 0i64;
                for item in self.content.table("catalog", "p_itemtable") {
                    if i(item, "ShowType") == id && self.owned(i(item, "ID")).unwrap_or(0) > 0 {
                        count += 1;
                    }
                }
                return Ok(Some(count));
            }
            if matches("GES_FinishTaskTagCount") && id > 0 {
                let finished: HashSet<i64> = query(
                    self.db()?,
                    "SELECT task FROM offline_quest WHERE role=?1 AND finished=1",
                    [role],
                )?
                .iter()
                .map(|r| i(r, "task"))
                .collect();
                let count = self
                    .content
                    .table("catalog", "p_taskslist_poiquest")
                    .iter()
                    .filter(|t| {
                        finished.contains(&i(t, "ID")) && numbers(t, "tag").contains(&id)
                    })
                    .count() as i64;
                return Ok(Some(count));
            }
            if matches("GES_DungeonTypeIdCount") && id > 0 {
                let count = query(
                    self.db()?,
                    "SELECT dungeon FROM qy_dungeon_finish WHERE role=?1 AND count>0",
                    [role],
                )?
                .iter()
                .filter(|r| {
                    self.content
                        .row("dungeons", "p_repeatabledungeonstable", i(r, "dungeon"))
                        .is_some_and(|d| i(d, "DungeonTypeID") == id)
                })
                .count() as i64;
                return Ok(Some(count));
            }
            if matches("GES_AffinityGiftCharCount") && id > 0 {
                let mut count = 0i64;
                for row in query(
                    self.db()?,
                    "SELECT data FROM qy_affinity WHERE role=?1",
                    [role],
                )? {
                    let info = self
                        .catalog()
                        .decode("msg.AffinityInfo", &blob(&row["data"])?)?;
                    if i(&info, "total_gift_count") >= id {
                        count += 1;
                    }
                }
                return Ok(Some(count));
            }
            if matches("GES_CharacterGemEquipCount") && id > 0 {
                let (team, _) = self.team()?;
                let count = rows(&team, "member_data")
                    .iter()
                    .filter(|m| {
                        rows(m, "gem_slots")
                            .iter()
                            .filter(|g| i(g, "gem_itemid") > 0)
                            .count() as i64
                            >= id
                    })
                    .count() as i64;
                return Ok(Some(count));
            }
        }
        Ok(None)
    }
    pub(super) fn feature_data(&self) -> Result<Vec<Value>> {
        for f in rows(&self.content.systems["tables"], "p_unlockfeaturetable") {
            let mut ready = true;
            for n in 1..=3 {
                let kind = i(f, &format!("SubType{n}"));
                if kind == 0 {
                    continue;
                }
                let p = self.event_progress(kind, rows(f, &format!("Args{n}")))?;
                if p.is_none_or(|v| v < i(f, &format!("NeedCount{n}"))) {
                    ready = false;
                    break;
                }
            }
            if ready {
                self.unlock("feature", i(f, "ID"))?;
            }
        }
        let read = self.unlocks("feature_read")?;
        Ok(self
            .unlocks("feature")?
            .into_iter()
            .filter(|id| {
                rows(&self.content.systems["tables"], "p_unlockfeaturetable")
                    .iter()
                    .any(|f| i(f, "ID") == *id)
            })
            .map(|id| json!({"feature_id":id,"is_read":read.contains(&id)}))
            .collect())
    }
    pub(super) fn condition_data(&self) -> Result<Vec<i64>> {
        let graphic_events: HashSet<i64> = rows(&self.content.seeds.graphics, "unlock_events")
            .iter()
            .map(|r| i(r, "ID"))
            .collect();
        for c in rows(&self.content.systems["tables"], "p_unlockconditiontable") {
            let id = i(c, "ID");
            let events = numbers(c, "FinishEvents");
            if !events.is_empty() && events.iter().all(|e| graphic_events.contains(e)) {
                let _ = self.graphic_condition(id)?;
            }
        }
        self.unlocks("condition")
    }
    pub(super) fn progression(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        let out=match name{
        "CS_UNLOCK_DATA_GET"=>{let features=self.feature_data()?;let conditions=self.condition_data()?;vec![self.r("SC_UNLOCK_DATA_GET",json!({"result":0,"unlock_condition_list":conditions,"unlock_feature_list":features}))?]},
        "CS_UNLOCK_FEATURE_PLAY_ANIMATION_REQ"=>{let id=i(r,"feature_id");let valid=self.feature_data()?.iter().any(|f|i(f,"feature_id")==id);if valid{self.unlock("feature_read",id)?;}vec![self.r("SC_UNLOCK_FEATURE_PLAY_ANIMATION_RSP",json!({"result":if valid{0}else{self.invalid()?}}))?]},
        "CS_CHANGE_WORLD_LEVEL"=>{let target=i(r,"world_level");let before=self.level()?;if target>i(&before,"world_level_max")||self.content.row("economy","p_worldleveltable",target).is_none(){vec![self.r("SC_CHANGE_WORLD_LEVEL",json!({"result":self.invalid()?,"world_level":i(&before,"world_level_cur")}))?]}else{self.set_feature_bytes(&format!("world_current_{}",self.role()?),target.to_string().as_bytes())?;vec![self.r("SC_CHANGE_WORLD_LEVEL",json!({"result":0,"world_level":target}))?,self.r("SC_PLAYER_LEVEL_DATA_NTF",json!({"result":0,"before_list":before,"update_list":self.level()?}))?]}},
        _=>return Ok(None)};
        Ok(Some(out))
    }
}
pub(super) fn reward_pairs(value: &Value, key: &str) -> Result<Vec<(i64, i64)>> {
    let r = rows(value, key);
    check(r.len() <= 128, "Reward list exceeds bound")?;
    r.iter()
        .map(|v| {
            let s = v.as_str().context("Reward is not a string")?;
            let (id, count) = s.split_once('=').context("Invalid reward item pair")?;
            let id = super::quest_actions::positive(id)?;
            let count = super::quest_actions::positive(count)?;
            check(
                id <= i64::from(u32::MAX) && count <= 1_000_000,
                "Reward quantity exceeds bound",
            )?;
            Ok((id, count))
        })
        .collect()
}
