use super::economy::numbers;
use super::*;

// Functional NPC coordinates are server-authoritative in cs_npc.proto: clients
// load `P_FunctionalNPCTable` metadata and ask for positions by MapID or NPC ID.
// Vector3Int uses fixed-point scale 100 (client divides by 100 to rebuild FVector/FRotator).
fn fixed_component(item: &Value) -> Option<i64> {
    let raw = item
        .as_f64()
        .or_else(|| item.as_str().and_then(|s| s.parse::<f64>().ok()))?;
    let scaled = (raw * 100.0).round();
    if scaled.is_finite() && scaled >= f64::from(i32::MIN) && scaled <= f64::from(i32::MAX) {
        Some(scaled as i64)
    } else {
        None
    }
}

fn fixed_vector(value: &Value) -> Option<Value> {
    let items = rows(value, "items");
    if items.len() < 4 {
        return None;
    }
    let x = fixed_component(&items[1])?;
    let y = fixed_component(&items[2])?;
    let z = fixed_component(&items[3])?;
    Some(json!({"x": x, "y": y, "z": z}))
}

impl Game {
    fn npc_pos_item(&self, object: &Value) -> Option<Value> {
        let pos = fixed_vector(object.get("Position")?)?;
        let rot = fixed_vector(object.get("Rotation")?)?;
        Some(json!({"id": i(object, "ID"), "pos": pos, "rot": rot}))
    }

    fn npc_positions_reply(
        &self,
        response: &str,
        result: i32,
        mut npcs: Vec<Value>,
    ) -> Result<Envelope> {
        npcs.sort_by_key(|n| i(n, "id"));
        npcs.dedup_by_key(|n| i(n, "id"));
        self.r(response, json!({"result": result, "npcs": npcs}))
    }

    pub(super) fn npcs(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        let table = || self.content.table("npc", "p_functionalnpctable");
        match name {
            "CS_NPC_POS_REQ" => {
                let maps = numbers(r, "map_ids");
                if maps.len() > 2000 || maps.iter().any(|m| *m <= 0) {
                    return Ok(Some(vec![self.npc_positions_reply(
                        "SC_NPC_POS_RES",
                        self.invalid()?,
                        Vec::new(),
                    )?]));
                }
                let map_set: HashSet<i64> = maps.into_iter().collect();
                let npcs = table()
                    .iter()
                    .filter(|object| map_set.contains(&i(object, "MapID")))
                    .filter_map(|object| self.npc_pos_item(object))
                    .collect();
                Ok(Some(vec![self.npc_positions_reply(
                    "SC_NPC_POS_RES",
                    0,
                    npcs,
                )?]))
            }
            "CS_NPC_POS_BY_ID_REQ" => {
                let ids = numbers(r, "npc_ids");
                if ids.len() > 200 || ids.iter().any(|id| *id <= 0) {
                    return Ok(Some(vec![self.npc_positions_reply(
                        "SC_NPC_POS_BY_ID_RES",
                        self.invalid()?,
                        Vec::new(),
                    )?]));
                }
                let id_set: HashSet<i64> = ids.into_iter().collect();
                let npcs = table()
                    .iter()
                    .filter(|object| id_set.contains(&i(object, "ID")))
                    .filter_map(|object| self.npc_pos_item(object))
                    .collect();
                Ok(Some(vec![self.npc_positions_reply(
                    "SC_NPC_POS_BY_ID_RES",
                    0,
                    npcs,
                )?]))
            }
            _ => Ok(None),
        }
    }
}
