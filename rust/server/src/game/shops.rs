use super::economy::{RuleViolation, check, numbers};
use super::*;
use rusqlite::params;
// p_shopgoodstable rows carry ItemNum; buff-shop rows describe a single serving.
fn unit_amount(row: &Value) -> i64 {
    if row.get("ItemNum").is_some() {
        i(row, "ItemNum")
    } else {
        1
    }
}
impl Game {
    fn shop_rows(&self, id: i64) -> Vec<&Value> {
        let Some(shop) = rows(&self.content.systems["tables"], "p_shoptable")
            .iter()
            .find(|r| i(r, "ID") == id)
        else {
            return vec![];
        };
        let groups = numbers(shop, "GoodsGroupArray");
        // ShopType Buff (1) goods live in p_shopbufftable; Item (2) shops use p_shopgoodstable.
        let table = if i(shop, "Type") == 1 {
            "p_shopbufftable"
        } else {
            "p_shopgoodstable"
        };
        let mut goods = rows(&self.content.systems["tables"], table)
            .iter()
            .filter(|r| groups.contains(&i(r, "Group")))
            .collect::<Vec<_>>();
        goods.sort_by_key(|r| i(r, "ID"));
        goods
    }
    fn shop_ready(&self, id: i64) -> bool {
        rows(&self.content.systems["tables"], "p_shoptable")
            .iter()
            .any(|r| {
                let cond = i(r, "UnlockCondition");
                i(r, "ID") == id
                    && (cond == 0 || self.has_unlock("condition", cond).unwrap_or(false))
                    && i(r, "ElapsedTime") == 0
            })
    }
    pub(super) fn shop_has_goods(&self, shop: i64) -> bool {
        !self.shop_rows(shop).is_empty()
    }
    pub(super) fn shop_purchased(&self, shop: i64) -> Result<bool> {
        for row in self.shop_rows(shop) {
            if !query(
                self.db()?,
                "SELECT 1 AS present FROM qy_shop_purchase WHERE role=?1 AND goods=?2 LIMIT 1",
                params![self.role()?, i(row, "ID")],
            )?
            .is_empty()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn shop_period(&self, limit_type: i64) -> Result<String> {
        if limit_type == 0 || limit_type == 4 {
            return Ok("permanent".into());
        }
        let offset = i(self.content.domain("events_policy"), "reset_offset_minutes");
        let day = super::gacha::day(crate::now() as i64, offset);
        Ok(match limit_type {
            1 => format!("shop:day:{day}"),
            2 => format!("shop:week:{}", super::dungeons::week_start(&day)?),
            3 => format!("shop:month:{}", &day[..6]),
            _ => "permanent".into(),
        })
    }
    fn shop_bought_in_period(&self, goods_id: i64, period: &str) -> Result<i64> {
        Ok(query(
            self.db()?,
            "SELECT count FROM qy_shop_purchase WHERE role=?1 AND goods=?2 AND period=?3",
            params![self.role()?, goods_id, period],
        )?
        .first()
        .map_or(0, |r| i(r, "count")))
    }
    fn shop_good_window(&self, row: &Value) -> Result<(i64, i64, bool)> {
        let time_type = i(row, "TimeType");
        if time_type == 0 {
            return Ok((0, 0, true));
        }
        if time_type != 1 {
            return Ok((0, 0, false));
        }
        let offset = i(self.content.domain("events_policy"), "reset_offset_minutes");
        let start = super::events::epoch(row["StartTime"].as_str().unwrap_or(""), offset)?;
        let end = super::events::epoch(row["EndTime"].as_str().unwrap_or(""), offset)?;
        let now = crate::now() as i64;
        Ok((
            start.max(0),
            end.max(0),
            (start == 0 || now >= start) && (end == 0 || now <= end),
        ))
    }
    fn shop_good_ready(&self, row: &Value) -> Result<bool> {
        let limit_type = i(row, "LimitType");
        if !(0..=4).contains(&limit_type)
            || !self.shop_good_window(row)?.2
            || unit_amount(row) <= 0
            || i(row, "CostNum") < 0
            || self.content.item(i(row, "CostID")).is_none()
            || !self.supports_item(i(row, "ItemID"))
        {
            return Ok(false);
        }
        let condition = rows(
            &self.content.systems["tables"],
            "p_shopgoodspreconditiontable",
        )
        .iter()
        .find(|r| i(r, "ID") == i(row, "ID"));
        if let Some(c) = condition {
            let e = &self.content.systems["enums"]["ShopPrecondType"];
            for n in 1..=3 {
                let kind = i(c, &format!("PrecondType{n}"));
                if kind == 0 {
                    continue;
                }
                let args = numbers(c, &format!("Params{n}"));
                let met = if kind == i(e, "PlayerLevel") {
                    args.len() == 1 && i(&self.level()?, "team_level") >= args[0]
                } else if kind == i(e, "FinishTaskID") {
                    args.len() == 1
                        && self
                            .quest(1, args[0])?
                            .is_some_and(|(_, finished)| finished)
                } else if kind == i(e, "LoginDays") {
                    args.len() == 1 && args[0] <= 1
                } else if kind == i(e, "FeatureUnlock") {
                    args.len() == 1 && self.has_unlock("feature", args[0])?
                } else {
                    false
                };
                if !met {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
    fn shop_data(&self, id: i64) -> Result<Value> {
        let mut goods = Vec::new();
        for r in self.shop_rows(id) {
            let limit_type = i(r, "LimitType");
            let period = self.shop_period(limit_type)?;
            let bought = if limit_type > 0 {
                self.shop_bought_in_period(i(r, "ID"), &period)?
            } else {
                0
            };
            let (start, end, _) = self.shop_good_window(r).unwrap_or((0, 0, false));
            goods.push(json!({
                "id": i(r, "ID"),
                "money_id": i(r, "CostID"),
                "money_num": i(r, "CostNum"),
                "period_type": limit_type.clamp(0, 4),
                "period_num": bought,
                "start_time": start,
                "end_time": end,
                "precond_met": self.shop_ready(id) && self.shop_good_ready(r)?
            }));
        }
        Ok(json!({"shop_id":id,"goods":goods,"next_refresh_time":0}))
    }
    pub(super) fn shops(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        if name == "CS_SHOP_GOODS" {
            let id = i(r, "shop_id");
            let mut data = self.shop_data(id)?;
            data["result"] = json!(if rows(&self.content.systems["tables"], "p_shoptable")
                .iter()
                .any(|r| i(r, "ID") == id)
            {
                0
            } else {
                self.invalid()?
            });
            return Ok(Some(vec![self.r("SC_SHOP_GOODS", data)?]));
        }
        if name == "CS_MULTI_SHOP_GOODS" {
            let ids = numbers(r, "shop_ids");
            let valid = ids.len() <= 64
                && ids.iter().collect::<HashSet<_>>().len() == ids.len()
                && ids.iter().all(|id| {
                    rows(&self.content.systems["tables"], "p_shoptable")
                        .iter()
                        .any(|r| i(r, "ID") == *id)
                });
            return Ok(Some(vec![self.r("SC_MULTI_SHOP_GOODS",if valid{json!({"result":0,"shop_infos":ids.iter().map(|id|self.shop_data(*id)).collect::<Result<Vec<_>>>()?})}else{json!({"result":self.invalid()?})})?]));
        }
        if name != "CS_SHOP_BUY" {
            return Ok(None);
        }
        let shop = i(r, "shop_id");
        let goods = rows(r, "goods");
        let result=self.economic_tx(||{check(self.shop_ready(shop)&&(1..=64).contains(&goods.len())&&goods.iter().map(|g|i(g,"id")).collect::<HashSet<_>>().len()==goods.len()&&goods.iter().all(|g|(1..=1000).contains(&i(g,"num"))),"Shop purchase invalid")?;let available=self.shop_rows(shop);let mut changes=Vec::new();for g in goods{let d=available.iter().find(|d|i(d,"ID")==i(g,"id")).ok_or_else(||RuleViolation("Goods unavailable in this shop".into()))?;check(self.shop_good_ready(d)?,"Shop schedule or goods rules unavailable")?;let count=i(g,"num");let limit_type=i(d,"LimitType");let period=self.shop_period(limit_type)?;let limit_num=i(d,"LimitNum");if limit_type>0&&limit_num>0{let bought=self.shop_bought_in_period(i(d,"ID"),&period)?;check(bought.checked_add(count).is_some_and(|n|n<=limit_num),"Shop purchase limit reached")?;}let cost=i(d,"CostNum").checked_mul(count).context("Shop cost overflow")?;let amount=unit_amount(d).checked_mul(count).context("Shop amount overflow")?;let costs=if cost>0{vec![(i(d,"CostID"),cost)]}else{vec![]};changes.extend(self.exchange(&costs,&[(i(d,"ItemID"),amount)],&format!("shop:{shop}:{}",i(d,"ID")),self.content.enum_value("EnmItemReason","ENM_ITEM_CHANGE_SHOP_BUY")?)?);self.db()?.execute("INSERT INTO qy_shop_purchase VALUES(?1,?2,?3,?4) ON CONFLICT(role,goods,period) DO UPDATE SET count=count+excluded.count",params![self.role()?,i(d,"ID"),period,count])?;}let mut out=vec![self.r("SC_SHOP_BUY",json!({"result":0,"shop_id":shop,"goods":goods}))?];out.extend(self.batch(changes)?);Ok(out)});
        Ok(Some(self.economic_result(
            result,
            "SC_SHOP_BUY",
            json!({"shop_id":shop}),
        )?))
    }
}
