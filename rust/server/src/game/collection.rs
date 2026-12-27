use super::economy::{RuleViolation, numbers};
use super::*;
use rusqlite::params;

// Server-spawned collectibles carry a uniq_id at or above DYNAMIC_UID_BASE.
// The client treats every uniq_id at or above that bound as a dynamic object
// (`lt_BW_CO_CollectionUtil.lua` IsDynamicCollectionUID) and resolves the
// client configuration through `from_id` instead of its own uniq_id.
const DYNAMIC_UID_BASE: i64 = 1_000_000_000;
const DYNAMIC_UID_MAX: i64 = 4_294_967_295;
// `c_collectsystemconst.ServerLockStateID` is 1002 and marks an object the
// server keeps locked until an unlock condition is satisfied.
const SERVER_LOCK_STATE: i64 = 1002;
// `DataEnumTypeConfig.CollectUnlockType` is {BattleWin=1, TaskStepFinish=2,
// LockPicking=3}; the client only implements the lock-picking branch, the
// other two are server-side conditions.
const UNLOCK_BATTLE_WIN: i64 = 1;
const UNLOCK_TASK_STEP: i64 = 2;
const UNLOCK_LOCK_PICKING: i64 = 3;
impl Game {
    fn collection_config(&self, uniq_id: i64) -> Result<Option<(&Value, &Value)>> {
        let Some(object) = self
            .content
            .row("collection", "p_worldcollectobjtable", uniq_id)
        else {
            return Ok(None);
        };
        let Some(config) =
            self.content
                .row("collection", "p_collectiontable", i(object, "TemplateID"))
        else {
            return Ok(None);
        };
        Ok(Some((object, config)))
    }

    fn collection_dynamic(&self, uniq_id: i64) -> Result<Option<Value>> {
        if uniq_id < DYNAMIC_UID_BASE {
            return Ok(None);
        }
        Ok(query(
            self.db()?,
            "SELECT uniq_id,cfg_id,parent_uid,block_id,x,y,z,pitch,yaw,roll,status,status_time,from_type,from_id,fx,fy,fz FROM qy_collection_dynamic WHERE role=?1 AND uniq_id=?2",
            params![self.role()?, uniq_id],
        )?
        .into_iter()
        .next())
    }

    pub(super) fn collection_status(&self, uniq_id: i64) -> Result<i64> {
        if let Some(dynamic) = self.collection_dynamic(uniq_id)? {
            return Ok(i(&dynamic, "status"));
        }
        if let Some(row) = query(
            self.db()?,
            "SELECT status FROM qy_collection WHERE role=?1 AND uniq_id=?2",
            params![self.role()?, uniq_id],
        )?
        .first()
        {
            return Ok(i(row, "status"));
        }
        // c_collectsystemconst.ServerLockStateID is 1002; a still-locked object
        // is reported ECS_LOCK until a logic event unlocks it. Everything else
        // is available to collect.
        let locked = self
            .content
            .row("collection", "c_worldcollectclientdata", uniq_id)
            .is_some_and(|r| i(r, "InitialState") == SERVER_LOCK_STATE);
        Ok(if locked { 0 } else { 1 })
    }

    fn collection_item(&self, uniq_id: i64, object: &Value, status: i64) -> Value {
        json!({
            "uniq_id": uniq_id,
            "cfg_id": i(object, "TemplateID"),
            "status": status,
            "status_time": 0,
            "block_id": i(object, "BlockID"),
            "location": {"x": i(object, "PosX"), "y": i(object, "PosY"), "z": i(object, "PosZ")},
            "rotation": {"pitch": i(object, "Pitch"), "yaw": i(object, "Direction"), "roll": i(object, "Roll")},
            "from_type": 1,
            "from_id": 0,
            "from_location": {"x": i(object, "PosX"), "y": i(object, "PosY"), "z": i(object, "PosZ")},
        })
    }

    fn collection_dynamic_item(&self, row: &Value) -> Value {
        json!({
            "uniq_id": i(row, "uniq_id"),
            "cfg_id": i(row, "cfg_id"),
            "status": i(row, "status"),
            "status_time": i(row, "status_time"),
            "block_id": i(row, "block_id"),
            "location": {"x": i(row, "x"), "y": i(row, "y"), "z": i(row, "z")},
            "rotation": {"pitch": i(row, "pitch"), "yaw": i(row, "yaw"), "roll": i(row, "roll")},
            "from_type": i(row, "from_type"),
            "from_id": i(row, "from_id"),
            "from_location": {"x": i(row, "fx"), "y": i(row, "fy"), "z": i(row, "fz")},
        })
    }

    fn collection_operate_reply(&self, uniq_id: i64, status: i64, result: i32) -> Result<Envelope> {
        let item = match self.collection_config(uniq_id)? {
            Some((object, _)) => self.collection_item(uniq_id, object, status),
            None => json!({"uniq_id": uniq_id}),
        };
        self.r(
            "SC_COLLECTION_OPERATE",
            json!({"result": result, "collection_item": item}),
        )
    }

    // The client already builds every static object's default status locally in
    // BuildStaticItemInfo (ECS_LOCK for InitialState == 1002, ECS_CAN_COLLECT
    // otherwise), which matches collection_status for unpersisted rows. Sending
    // all ~3,410 static defaults for a city-wide block_list makes one ~220 KB
    // CSMsgPkg envelope that corrupts the client's receive queue and fails
    // ConnectInfo.OnRecvMsg pb.decode, stalling map loading. Only send persisted
    // status overrides; untouched objects keep their identical local defaults.
    fn collection_list(&self, r: &Value) -> Result<Vec<Envelope>> {
        let blocks: HashSet<i64> = numbers(r, "block_list").into_iter().collect();
        let persisted: HashMap<i64, i64> = query(
            self.db()?,
            "SELECT uniq_id, status FROM qy_collection WHERE role=?1",
            params![self.role()?],
        )?
        .into_iter()
        .map(|row| (i(&row, "uniq_id"), i(&row, "status")))
        .collect();
        let mut items = Vec::new();
        for object in self.content.table("collection", "p_worldcollectobjtable") {
            if !blocks.contains(&i(object, "BlockID")) {
                continue;
            }
            let uniq_id = i(object, "ID");
            let Some(&status) = persisted.get(&uniq_id) else {
                continue;
            };
            items.push(self.collection_item(uniq_id, object, status));
        }
        // `skip_dynamic` requests the static listing only; dynamic collectibles
        // the server spawned are otherwise returned with their persisted state.
        if !flag(r, "skip_dynamic") {
            for row in query(
                self.db()?,
                "SELECT uniq_id,cfg_id,parent_uid,block_id,x,y,z,pitch,yaw,roll,status,status_time,from_type,from_id,fx,fy,fz FROM qy_collection_dynamic WHERE role=?1 ORDER BY uniq_id",
                params![self.role()?],
            )? {
                if !blocks.contains(&i(&row, "block_id")) {
                    continue;
                }
                items.push(self.collection_dynamic_item(&row));
            }
        }
        items.sort_by_key(|item| i(item, "uniq_id"));
        Ok(vec![self.r(
            "SC_COLLECTION_GET_LIST",
            json!({"result": 0, "item_list": items}),
        )?])
    }

    // p_collectiondroptable maps a container's CollectionDropID to its child
    // templates. Every GroupID is an independent scatter slot and the rows of
    // one group are rolled by their relative Weight.
    fn collection_children(&self, drop_id: i64) -> Result<Vec<i64>> {
        let mut groups: std::collections::BTreeMap<i64, Vec<(i64, i64)>> =
            std::collections::BTreeMap::new();
        for row in self.content.table("collection", "p_collectiondroptable") {
            if i(row, "CollectionDropID") != drop_id {
                continue;
            }
            let weight = i(row, "Weight");
            ensure!(
                weight > 0 && i(row, "CollectionID") > 0,
                "Authored collection drop entry is invalid"
            );
            groups
                .entry(i(row, "GroupID"))
                .or_default()
                .push((weight, i(row, "CollectionID")));
        }
        ensure!(
            !groups.is_empty(),
            "Authored collection drop group is missing"
        );
        let mut children = Vec::new();
        for (group, rows) in groups {
            let total: i64 = rows.iter().map(|(w, _)| *w).sum();
            ensure!(total > 0, "Authored collection drop weights are empty");
            let mut pick = self.collection_random(total)?;
            let mut chosen = rows[0].1;
            for (weight, id) in &rows {
                if pick < *weight {
                    chosen = *id;
                    break;
                }
                pick -= weight;
            }
            tracing::debug!(
                event = "COLLECTION_CHILD_SELECTED",
                group,
                template = chosen
            );
            children.push(chosen);
        }
        Ok(children)
    }

    fn collection_random(&self, bound: i64) -> Result<i64> {
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("Random source failed: {e}"))?;
        Ok(i64::from_be_bytes(bytes) % bound)
    }

    fn collection_next_uid(&self) -> Result<i64> {
        let highest: i64 = self.db()?.query_row(
            "SELECT COALESCE(MAX(uniq_id),?2) FROM qy_collection_dynamic WHERE role=?1",
            params![self.role()?, DYNAMIC_UID_BASE],
            |r| r.get(0),
        )?;
        ensure!(
            highest < DYNAMIC_UID_MAX,
            "Dynamic collectible identity range is exhausted"
        );
        Ok(highest + 1)
    }

    // Containers scatter their child collectibles around the container. The
    // container template carries the scatter geometry (`angle` in degrees and
    // `radius` in world units); the children are placed on that circle and the
    // client keeps them because the server owns their state.
    fn collection_scatter(&self, parent: &Value, config: &Value) -> Result<Vec<Envelope>> {
        let role = self.role()?;
        let parent_uid = i(parent, "ID");
        let radius = i(config, "radius").max(0);
        let angle = i(config, "angle");
        let children = self.collection_children(i(config, "CollectionDropID"))?;
        ensure!(
            children.len() <= 16,
            "Authored container scatter exceeds bound"
        );
        let mut items = Vec::new();
        for (index, template) in children.into_iter().enumerate() {
            if self
                .content
                .row("collection", "p_collectiontable", template)
                .is_none()
            {
                continue;
            }
            let uniq_id = self.collection_next_uid()?;
            // The scatter starts at the container's own heading and steps by the
            // authored angle so the children fan out around the opened object.
            let step = angle as f64 * index as f64;
            let heading = i(parent, "Direction") as f64;
            let theta = (heading + step).to_radians();
            let x = i(parent, "PosX") + (radius as f64 * theta.cos()).round() as i64;
            let y = i(parent, "PosY") + (radius as f64 * theta.sin()).round() as i64;
            let z = i(parent, "PosZ");
            self.db()?.execute(
                "INSERT INTO qy_collection_dynamic VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
                params![
                    role,
                    uniq_id,
                    template,
                    parent_uid,
                    i(parent, "BlockID"),
                    x,
                    y,
                    z,
                    i(parent, "Pitch"),
                    i(parent, "Direction"),
                    i(parent, "Roll"),
                    1,
                    crate::now(),
                    2,
                    parent_uid,
                    i(parent, "PosX"),
                    i(parent, "PosY"),
                    i(parent, "PosZ"),
                ],
            )?;
            items.push(self.collection_dynamic_item(&query(
                self.db()?,
                "SELECT uniq_id,cfg_id,parent_uid,block_id,x,y,z,pitch,yaw,roll,status,status_time,from_type,from_id,fx,fy,fz FROM qy_collection_dynamic WHERE role=?1 AND uniq_id=?2",
                params![role, uniq_id],
            )?
            .remove(0)));
        }
        Ok(vec![self.r(
            "SC_COLLECTION_DATA_NTF",
            json!({"delete_uid": [], "ntf_list": items}),
        )?])
    }

    fn collection_operate(&self, r: &Value) -> Result<Vec<Envelope>> {
        let role = self.role()?;
        let uniq_id = i(r, "uniq_id");
        let op = i(r, "op");
        // A server-spawned collectible resolves through its persisted row.
        if let Some(dynamic) = self.collection_dynamic(uniq_id)? {
            return self.collection_operate_dynamic(&dynamic, op);
        }
        let Some((object, config)) = self.collection_config(uniq_id)? else {
            return Ok(vec![self.collection_operate_reply(
                uniq_id,
                0,
                self.invalid()?,
            )?]);
        };
        let current = self.collection_status(uniq_id)?;
        let finished = if flag(config, "AutoDestroy") { 3 } else { 2 };
        match op {
            1 => {
                if current != 1 {
                    // Already collected or destroyed: idempotent success without a
                    // second grant. Still-locked objects are rejected as invalid.
                    let result = if current == 0 { self.invalid()? } else { 0 };
                    return Ok(vec![
                        self.collection_operate_reply(uniq_id, current, result)?,
                    ]);
                }
                if numbers(config, "DropID").is_empty() {
                    if i(config, "CollectionDropID") > 0 {
                        // A container scatters its child collectibles; the children
                        // carry the reward and the container itself yields nothing.
                        let mut out = vec![self.collection_operate_reply(uniq_id, finished, 0)?];
                        self.db()?.execute(
                            "INSERT INTO qy_collection VALUES(?1,?2,?3) ON CONFLICT(role,uniq_id) DO UPDATE SET status=excluded.status",
                            params![role, uniq_id, finished],
                        )?;
                        out.extend(self.collection_scatter(object, config)?);
                        return Ok(out);
                    }
                    // Templates without a DropID and without a drop group would
                    // otherwise be consumed permanently with zero reward. Keep them
                    // collectable and report unavailable.
                    tracing::warn!(
                        event = "COLLECTION_CONTAINER_UNAVAILABLE",
                        role,
                        uniq_id,
                        template = i(config, "ID")
                    );
                    return Ok(vec![self.collection_operate_reply(
                        uniq_id,
                        current,
                        self.catalog().code("ENM_TEXT_CMD_FORBIDDEN_BY_SERVER")?,
                    )?]);
                }
                let source = format!("collection:{role}:{uniq_id}");
                let reason = self
                    .content
                    .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_COLLECT")?;
                let result = self.economic_tx(|| {
                    let mut assets = Vec::new();
                    for id in numbers(config, "DropID") {
                        assets.extend(self.fixed_drop(id)?);
                    }
                    let changes = self.grant_assets(&assets, &source, reason)?;
                    self.db()?.execute(
                        "INSERT INTO qy_collection VALUES(?1,?2,?3) ON CONFLICT(role,uniq_id) DO UPDATE SET status=excluded.status",
                        params![role, uniq_id, finished],
                    )?;
                    Ok(changes)
                });
                match result {
                    Ok(mut changes) => {
                        changes.push(self.collection_operate_reply(uniq_id, finished, 0)?);
                        // A collected object reports its affinity event: a chest
                        // is an opened chest, every other object is collected.
                        let event = if i(config, "CollectionType") == 1 {
                            4
                        } else {
                            3
                        };
                        self.affinity_run_team_event(event, &mut changes)?;
                        Ok(changes)
                    }
                    Err(e) if e.downcast_ref::<RuleViolation>().is_some() => {
                        tracing::warn!(event = "COLLECTION_REJECTED", role, uniq_id, reason = %e);
                        Ok(vec![self.collection_operate_reply(
                            uniq_id,
                            current,
                            self.invalid()?,
                        )?])
                    }
                    Err(e) => Err(e),
                }
            }
            2 => {
                self.db()?.execute(
                    "INSERT INTO qy_collection VALUES(?1,?2,3) ON CONFLICT(role,uniq_id) DO UPDATE SET status=3",
                    params![role, uniq_id],
                )?;
                Ok(vec![self.collection_operate_reply(uniq_id, 3, 0)?])
            }
            _ => Ok(vec![self.collection_operate_reply(
                uniq_id,
                current,
                self.invalid()?,
            )?]),
        }
    }

    fn collection_operate_dynamic(&self, row: &Value, op: i64) -> Result<Vec<Envelope>> {
        let role = self.role()?;
        let uniq_id = i(row, "uniq_id");
        let template = i(row, "cfg_id");
        let current = i(row, "status");
        match op {
            1 => {
                if current != 1 {
                    return Ok(vec![self.collection_operate_reply(
                        uniq_id,
                        current,
                        if current == 0 { self.invalid()? } else { 0 },
                    )?]);
                }
                let Some(config) = self
                    .content
                    .row("collection", "p_collectiontable", template)
                else {
                    return Ok(vec![self.collection_operate_reply(
                        uniq_id,
                        current,
                        self.invalid()?,
                    )?]);
                };
                if numbers(config, "DropID").is_empty() {
                    // A scattered child without its own reward stays collectable
                    // rather than being consumed for nothing.
                    tracing::warn!(
                        event = "COLLECTION_CHILD_UNAVAILABLE",
                        role,
                        uniq_id,
                        template
                    );
                    return Ok(vec![self.collection_operate_reply(
                        uniq_id,
                        current,
                        self.catalog().code("ENM_TEXT_CMD_FORBIDDEN_BY_SERVER")?,
                    )?]);
                }
                let finished = if flag(config, "AutoDestroy") { 3 } else { 2 };
                let source = format!("collection-child:{role}:{uniq_id}");
                let reason = self
                    .content
                    .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_COLLECT")?;
                let result = self.economic_tx(|| {
                    let mut assets = Vec::new();
                    for id in numbers(config, "DropID") {
                        assets.extend(self.fixed_drop(id)?);
                    }
                    let changes = self.grant_assets(&assets, &source, reason)?;
                    self.db()?.execute(
                        "UPDATE qy_collection_dynamic SET status=?1,status_time=?2 WHERE role=?3 AND uniq_id=?4",
                        params![finished, crate::now(), role, uniq_id],
                    )?;
                    Ok(changes)
                });
                match result {
                    Ok(mut changes) => {
                        let item = self.collection_dynamic_item(&query(
                            self.db()?,
                            "SELECT uniq_id,cfg_id,parent_uid,block_id,x,y,z,pitch,yaw,roll,status,status_time,from_type,from_id,fx,fy,fz FROM qy_collection_dynamic WHERE role=?1 AND uniq_id=?2",
                            params![role, uniq_id],
                        )?
                        .remove(0));
                        changes.push(self.r(
                            "SC_COLLECTION_OPERATE",
                            json!({"result": 0, "collection_item": item}),
                        )?);
                        Ok(changes)
                    }
                    Err(e) if e.downcast_ref::<RuleViolation>().is_some() => {
                        tracing::warn!(event = "COLLECTION_REJECTED", role, uniq_id, reason = %e);
                        Ok(vec![self.collection_operate_reply(
                            uniq_id,
                            current,
                            self.invalid()?,
                        )?])
                    }
                    Err(e) => Err(e),
                }
            }
            2 => {
                self.db()?.execute(
                    "UPDATE qy_collection_dynamic SET status=3,status_time=?1 WHERE role=?2 AND uniq_id=?3",
                    params![crate::now(), role, uniq_id],
                )?;
                Ok(vec![self.collection_operate_reply(uniq_id, 3, 0)?])
            }
            _ => Ok(vec![self.collection_operate_reply(
                uniq_id,
                current,
                self.invalid()?,
            )?]),
        }
    }

    // Locked collectibles stay ECS_LOCK until their unlock condition is met.
    // The unlock condition is authored per object: `CollectUnlockType` selects
    // the trigger and `UnlockParam` carries its identity.
    pub(super) fn collection_unlock(&self, kind: i64, parameter: i64) -> Result<Vec<Envelope>> {
        if kind <= 0 || parameter <= 0 {
            return Ok(Vec::new());
        }
        let role = self.role()?;
        let mut items = Vec::new();
        for object in self.content.table("collection", "p_worldcollectobjtable") {
            if i(object, "CollectUnlockType") != kind {
                continue;
            }
            if numbers(object, "UnlockParam") != [parameter] {
                continue;
            }
            let uniq_id = i(object, "ID");
            let status = self.collection_status(uniq_id)?;
            if status != 0 {
                continue;
            }
            self.db()?.execute(
                "INSERT INTO qy_collection VALUES(?1,?2,1) ON CONFLICT(role,uniq_id) DO UPDATE SET status=1",
                params![role, uniq_id],
            )?;
            tracing::info!(
                event = "COLLECTION_UNLOCKED",
                role,
                uniq_id,
                unlock_type = kind,
                parameter
            );
            items.push(self.collection_item(uniq_id, object, 1));
        }
        if items.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![self.r(
            "SC_COLLECTION_DATA_NTF",
            json!({"delete_uid": [], "ntf_list": items}),
        )?])
    }

    pub(super) fn collection_unlock_battle(&self, battle: i64) -> Result<Vec<Envelope>> {
        self.collection_unlock(UNLOCK_BATTLE_WIN, battle)
    }

    pub(super) fn collection_unlock_step(&self, step: i64) -> Result<Vec<Envelope>> {
        self.collection_unlock(UNLOCK_TASK_STEP, step)
    }

    pub(super) fn collection_unlock_lock(&self, lock: i64) -> Result<Vec<Envelope>> {
        self.collection_unlock(UNLOCK_LOCK_PICKING, lock)
    }

    // `CS_LockPicking_Action_Req` carries the lock instance the client opened
    // and the mini-game result. A successful open unlocks every collectible
    // whose authored `CollectUnlockType` is LockPicking for that instance.
    pub(super) fn collection_lock_picking(&self, r: &Value) -> Result<Vec<Envelope>> {
        let lock = i(r, "lock_instance_id");
        let success = flag(r, "is_success");
        let known = self
            .content
            .row("collection", "p_lockinstancetable", lock)
            .is_some();
        let mut out = Vec::new();
        if success && known {
            out.extend(self.collection_unlock_lock(lock)?);
        }
        out.push(self.r(
            "SC_LOCK_PICKING_ACTION_RSP",
            json!({
                "result": if known { 0 } else { self.invalid()? },
                "is_success": success && known,
                "info": {},
                "no_consume": false
            }),
        )?);
        Ok(out)
    }

    pub(super) fn collection(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        let out = match name {
            "CS_COLLECTION_GET_LIST" => self.collection_list(r)?,
            "CS_COLLECTION_OPERATE" => self.collection_operate(r)?,
            "CS_LOCK_PICKING_ACTION_REQ" => self.collection_lock_picking(r)?,
            _ => return Ok(None),
        };
        Ok(Some(out))
    }
}
