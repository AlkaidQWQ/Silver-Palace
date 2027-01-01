use super::economy::{RuleViolation, check};
use super::*;
use rusqlite::params;
impl Game {
    fn store_rows(&self) -> impl Iterator<Item = &Value> {
        self.content
            .table("menus", "p_storetable_item")
            .iter()
            .chain(self.content.table("menus", "p_storetable_gift"))
    }
    fn store_period(&self, limit_type: i64) -> Result<Option<String>> {
        let e = &self.content.domain("menus")["enums"]["StoreLimitType"];
        if limit_type == 0 || limit_type == i(e, "Unlimited") {
            return Ok(None);
        }
        if limit_type == i(e, "Forever") {
            return Ok(Some("store:permanent".into()));
        }
        let offset = i(self.content.domain("events_policy"), "reset_offset_minutes");
        let day = super::gacha::day(crate::now() as i64, offset);
        if limit_type == i(e, "Daily") {
            return Ok(Some(format!("store:day:{day}")));
        }
        if limit_type == i(e, "Weekly") {
            return Ok(Some(format!(
                "store:week:{}",
                super::dungeons::week_start(&day)?
            )));
        }
        if limit_type == i(e, "Monthly") {
            return Ok(Some(format!("store:month:{}", &day[..6])));
        }
        Ok(None)
    }
    fn store_purchased(&self, id: i64, period: &str) -> Result<i64> {
        Ok(query(
            self.db()?,
            "SELECT count FROM qy_shop_purchase WHERE role=?1 AND goods=?2 AND period=?3",
            params![self.role()?, id, period],
        )?
        .first()
        .map_or(0, |r| i(r, "count")))
    }
    fn store_window(&self, r: &Value) -> Result<(i64, i64, bool)> {
        let offset = i(self.content.domain("events_policy"), "reset_offset_minutes");
        let parse = |key: &str| -> Result<i64> {
            match r[key].as_str() {
                None | Some("" | "0") => Ok(0),
                Some(s) => super::events::epoch(s, offset),
            }
        };
        let start = parse("On_Shelf_Time")?;
        let end = parse("Take_Down_Time")?;
        let now = crate::now() as i64;
        let open = (start == 0 || now >= start) && (end == 0 || now <= end);
        Ok((start, end, open))
    }
    fn store_unavailable(&self, r: &Value) -> Result<bool> {
        let kind = i(r, "Unavailable_Type");
        if kind == 0 {
            return Ok(false);
        }
        if kind == 3 {
            let args = rows(r, "Unavailable_Param");
            if args.len() == 2
                && let (Some(item), Some(cap)) = (
                    args[0].as_str().and_then(|s| s.parse::<i64>().ok()),
                    args[1].as_str().and_then(|s| s.parse::<i64>().ok()),
                )
            {
                return Ok(self.owned(item)? >= cap);
            }
        }
        Ok(true)
    }
    fn store_requirement(&self, r: &Value) -> Result<bool> {
        let kind = i(r, "Requirement_Type");
        if kind == 0 {
            return Ok(true);
        }
        let args = rows(r, "Requirement_Param");
        if args.len() != 1 {
            return Ok(false);
        }
        let Some(n) = args[0].as_str().and_then(|s| {
            if !s.is_empty() && s.len() <= 15 && s.bytes().all(|b| b.is_ascii_digit()) {
                s.parse::<i64>().ok()
            } else {
                None
            }
        }) else {
            return Ok(false);
        };
        if n <= 0 {
            return Ok(false);
        }
        let e = &self.content.domain("menus")["enums"]["StoreRequirementType"];
        Ok(if kind == i(e, "PlayerLv") {
            i(&self.level()?, "team_level") >= n
        } else if kind == i(e, "CharacterOwned") {
            self.characters()?.iter().any(|r| i(r, "character_id") == n)
        } else {
            false
        })
    }
    fn store_supported(&self, r: &Value) -> bool {
        let e = &self.content.domain("menus")["enums"];
        i(r, "Currency_Type") == i(&e["StoreCurrencyType"], "GameCurrency")
            && self.content.item(i(r, "Currency_Param")).is_some()
            && i(r, "Original_Price") >= 0
            && [0, 3].contains(&i(r, "Unavailable_Type"))
            && [
                0,
                i(&e["StoreLimitType"], "Unlimited"),
                i(&e["StoreLimitType"], "Daily"),
                i(&e["StoreLimitType"], "Weekly"),
                i(&e["StoreLimitType"], "Monthly"),
                i(&e["StoreLimitType"], "Forever"),
            ]
            .contains(&i(r, "Limit_Type"))
            && ["Discount_Start_Time", "Discount_End_Time"]
                .iter()
                .all(|key| matches!(r[*key].as_str(), None | Some("" | "0")))
            && i(r, "Discount_Price") == 0
            && rows(r, "Region_Exclude").is_empty()
            && rows(r, "Channel_Exclude").is_empty()
            && self.supports_item(i(r, "Item_Id"))
    }
    fn store_good(&self, r: &Value) -> Result<Value> {
        let (start, end, in_window) = self.store_window(r).unwrap_or((0, 0, false));
        let supported = self.store_supported(r) && in_window;
        let unavailable = self.store_unavailable(r)?;
        let eligible = supported && !unavailable && self.store_requirement(r)?;
        let e = &self.content.domain("menus")["enums"];
        let period = self.store_period(i(r, "Limit_Type"))?;
        let limited = period.is_some() && i(r, "Limit_Count") > 0;
        let remaining = if let Some(ref p) = period
            && limited
        {
            (i(r, "Limit_Count") - self.store_purchased(i(r, "ID"), p)?).max(0)
        } else {
            0
        };
        let mut max = if i(r, "max_count_once") > 0 {
            i(r, "max_count_once").min(1000)
        } else {
            1000
        };
        if limited {
            max = max.min(remaining);
        }
        if i(r, "Original_Price") > 0 {
            max = max.min(
                self.content
                    .currency(i(r, "Currency_Param"))
                    .map_or_else(|| self.stack(i(r, "Currency_Param")), |k| self.balance(k))?
                    / i(r, "Original_Price"),
            );
        }
        if !eligible {
            max = 0;
        }
        let price = if i(r, "Currency_Type") == i(&e["StoreCurrencyType"], "FiatCurrency") {
            vec![]
        } else {
            i(r, "Original_Price").to_string().into_bytes()
        };
        Ok(
            json!({"id":i(r,"ID"),"item_id":i(r,"Item_Id"),"item_num":i(r,"Item_num"),"currency_type":i(r,"Currency_Type"),"currency_param":i(r,"Currency_Param"),"original_price":price,"on_shelf_time":start.max(0),"take_down_time":end.max(0),"limit_count_once":max,"limit_type":i(r,"Limit_Type"),"limit_param":i(r,"Limit_Param"),"limit_count":i(r,"Limit_Count"),"requirement_type":i(r,"Requirement_Type"),"requirement_param":rows(r,"Requirement_Param").iter().map(|v|v.as_str().unwrap_or("").as_bytes().to_vec()).collect::<Vec<_>>(),"remaining_count":remaining,"requirement_met":eligible,"system_disable":!supported||unavailable}),
        )
    }
    fn store_list(&self, kind: i64) -> Result<Value> {
        let mut rows: Vec<_> = self
            .store_rows()
            .filter(|r| i(r, "Charge_Type") == kind && !flag(r, "Is_Hide"))
            .collect();
        rows.sort_by_key(|r| i(r, "ID"));
        Ok(
            json!({"result":0,"charge_type":kind,"goods":rows.iter().map(|r|self.store_good(r)).collect::<Result<Vec<_>>>()?}),
        )
    }
    pub(super) fn store(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        if name == "CS_MONEY_CHARGE_GOODS_LIST_REQ" {
            return Ok(Some(vec![
                self.r("SC_MONEY_CHARGE_GOODS_LIST_RSP", json!({"result":0}))?,
            ]));
        }
        let kind = i(r, "charge_type");
        if name == "CS_STORE_GOODS_LIST_REQ" {
            let valid = self
                .content
                .table("menus", "c_newstoretable")
                .iter()
                .any(|r| i(r, "ChargeType") == kind);
            return Ok(Some(vec![self.r(
                "SC_STORE_GOODS_LIST_RSP",
                if valid {
                    self.store_list(kind)?
                } else {
                    json!({"result":self.invalid()?,"charge_type":kind})
                },
            )?]));
        }
        if name != "CS_STORE_GOODS_BUY_REQ" {
            return Ok(None);
        }
        let id = i(r, "id");
        let count = i(r, "num");
        let fields = json!({"charge_type":kind,"id":id,"num":count});
        let result=self.economic_tx(||{check((1..=1000).contains(&count),"Store purchase count invalid")?;let row=self.store_rows().find(|r|i(r,"ID")==id&&i(r,"Charge_Type")==kind&&!flag(r,"Is_Hide")).ok_or_else(||RuleViolation("Store product unavailable".into()))?;check(self.store_supported(row)&&self.store_window(row)?.2&&!self.store_unavailable(row)?,"Store product rules unavailable")?;check(self.store_requirement(row)?&&count<=i(&self.store_good(row)?,"limit_count_once"),"Store requirements, balance or limit not met")?;
            let cost=i(row,"Original_Price").checked_mul(count).context("Store price overflow")?;let quantity=i(row,"Item_num").checked_mul(count).context("Store quantity overflow")?;let costs=if cost>0{vec![(i(row,"Currency_Param"),cost)]}else{vec![]};let changes=self.exchange(&costs,&[(i(row,"Item_Id"),quantity)],&format!("store:{id}"),self.content.enum_value("EnmItemReason","ENM_ITEM_CHANGE_STORE_BUY")?)?;let period=self.store_period(i(row,"Limit_Type"))?.unwrap_or_else(||"store:permanent".into());self.db()?.execute("INSERT INTO qy_shop_purchase VALUES(?1,?2,?3,?4) ON CONFLICT(role,goods,period) DO UPDATE SET count=count+excluded.count",params![self.role()?,id,period,count])?;let mut v=fields.clone();v["result"]=json!(0);let mut out=vec![self.r("SC_STORE_GOODS_BUY_RSP",v)?];out.extend(changes);let mut state=self.store_list(kind)?;state.as_object_mut().unwrap().remove("result");out.push(self.r("SC_STORE_GOODS_LIST_NTF",state)?);Ok(out)});
        Ok(Some(self.economic_result(
            result,
            "SC_STORE_GOODS_BUY_RSP",
            fields,
        )?))
    }
}
