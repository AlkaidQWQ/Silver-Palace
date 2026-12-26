use super::economy::{RuleViolation, numbers};
use super::*;
use rusqlite::params;

// Static world collectibles are the authored treasure chests and pickup points
// placed by `p_worldcollectobjtable`. The client derives each object's identity
// from that table and asks the server for the authoritative status; on
// `CS_COLLECTION_OPERATE` with op=COLLECT the server grants the configured drop
// and records the collected/destroyed state in `qy_collection`.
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

    fn collection_status(&self, uniq_id: i64) -> Result<i64> {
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
            .is_some_and(|r| i(r, "InitialState") == 1002);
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
        items.sort_by_key(|item| i(item, "uniq_id"));
        Ok(vec![self.r(
            "SC_COLLECTION_GET_LIST",
            json!({"result": 0, "item_list": items}),
        )?])
    }

    fn collection_operate(&self, r: &Value) -> Result<Vec<Envelope>> {
        let role = self.role()?;
        let uniq_id = i(r, "uniq_id");
        let op = i(r, "op");
        let Some((_object, config)) = self.collection_config(uniq_id)? else {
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
                    // Containers (CollectionDropID) and other DropID-less templates would
                    // otherwise be consumed permanently with zero reward. Keep them
                    // collectable and report unavailable until dynamic spawn is modelled.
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
                        "INSERT INTO qy_collection VALUES(?1,?2,?3)",
                        params![role, uniq_id, finished],
                    )?;
                    Ok(changes)
                });
                match result {
                    Ok(mut changes) => {
                        changes.push(self.collection_operate_reply(uniq_id, finished, 0)?);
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

    pub(super) fn collection(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        let out = match name {
            "CS_COLLECTION_GET_LIST" => self.collection_list(r)?,
            "CS_COLLECTION_OPERATE" => self.collection_operate(r)?,
            _ => return Ok(None),
        };
        Ok(Some(out))
    }
}
