use super::economy::check;
use super::*;
use rusqlite::params;

const MAILBOX_FEATURE: i64 = 2;
const REVELATION_FEATURE: i64 = 17;
const LAUNCH_MAIL_SOURCE: &str = "mail:launch";
const LAUNCH_MAIL_TOPUP_SOURCE: &str = "mail:launch80";
const LAUNCH_MAIL_TOPUP_ID: i64 = 5;
const MAIL_KEEP_SECONDS: i64 = 3650 * 24 * 3600;
const MAIL_LANGUAGE: &str = "zh_CN";
const MAIL_GRANT_CHUNK: i64 = 1_000_000;

struct LaunchMail {
    id: i64,
    title: &'static str,
    sender: &'static str,
    content: &'static str,
    items: &'static [(i64, i64)],
}

const LAUNCH_MAILS: &[LaunchMail] = &[
    LaunchMail {
        id: 1,
        title: "预约里程碑奖励",
        sender: "白银之城运营组",
        content: "本地私服按官方开服预约档位的 80 倍发放附件。领取后物品进入背包，不会在发信时直接到账。",
        items: &[
            (11051011, 1),
            (21100001, 2800),
            (1, 6_400_000),
            (11201003, 800),
        ],
    },
    LaunchMail {
        id: 2,
        title: "启程欢迎礼",
        sender: "白银之城运营组",
        content: "本地私服按官方开服欢迎礼的 80 倍发放附件。请在邮箱中领取。",
        items: &[(21100002, 1600), (21100005, 800)],
    },
    LaunchMail {
        id: 3,
        title: "制作组与启示补偿",
        sender: "白银之城运营组",
        content: "本地私服按官方开服补偿档位的 80 倍发放自选箱和抽卡票。请在邮箱中领取。",
        items: &[
            (60200001, 80),
            (60200002, 80),
            (21100002, 800),
            (21100001, 800),
            (21100005, 800),
        ],
    },
    LaunchMail {
        id: 4,
        title: "开服补给",
        sender: "白银之城运营组",
        content: "本地私服按官方开服补给的 80 倍发放晶体和稳定剂。请在邮箱中领取。",
        items: &[(770002, 8000), (21308001, 800)],
    },
];

impl Game {
    fn mail_type_sys(&self) -> Result<i64> {
        Ok(i64::from(
            self.content.enum_value("EMailType", "ENM_MAIL_TYPE_SYS")?,
        ))
    }
    fn mail_reason(&self) -> Result<i32> {
        self.content
            .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_MAIL")
    }
    fn mail_text(value: &Value) -> String {
        if let Some(text) = value.as_str() {
            return text.to_owned();
        }
        let Some(bytes) = value.as_array() else {
            return String::new();
        };
        String::from_utf8(
            bytes
                .iter()
                .filter_map(|n| n.as_u64().and_then(|b| u8::try_from(b).ok()))
                .collect(),
        )
        .unwrap_or_default()
    }
    fn mail_expire_time(now: i64) -> i64 {
        now.saturating_add(MAIL_KEEP_SECONDS)
    }
    fn normalize_mail(&self, data: &mut Value) -> Result<bool> {
        let mut changed = false;
        if i(data, "expire_time") == 0 {
            data["expire_time"] = json!(Self::mail_expire_time(crate::now() as i64));
            changed = true;
        }
        if let Some(contents) = data.get_mut("contents").and_then(Value::as_array_mut) {
            for content in contents {
                if Self::mail_text(&content["language"]) != MAIL_LANGUAGE {
                    content["language"] = json!(MAIL_LANGUAGE);
                    changed = true;
                }
                for key in ["title", "from", "content"] {
                    if content[key].as_array().is_some() {
                        content[key] = json!(Self::mail_text(&content[key]));
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.save_mail(data)?;
        }
        Ok(changed)
    }
    fn mail_row(&self, mail_id: i64) -> Result<Option<Value>> {
        let rows = query(
            self.db()?,
            "SELECT data FROM qy_mail WHERE role=?1 AND mail_id=?2",
            params![self.role()?, mail_id],
        )?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let mut data = self.catalog().decode("msg.MailData", &blob(&row["data"])?)?;
        self.normalize_mail(&mut data)?;
        Ok(Some(data))
    }
    fn save_mail(&self, data: &Value) -> Result<()> {
        let encoded = self.catalog().encode("msg.MailData", data)?;
        self.db()?.execute(
            "INSERT INTO qy_mail(role,mail_id,data) VALUES(?1,?2,?3) ON CONFLICT(role,mail_id) DO UPDATE SET data=excluded.data",
            params![self.role()?, i(data, "mail_id"), encoded],
        )?;
        Ok(())
    }
    fn mail_items(data: &Value) -> Vec<(i64, i64)> {
        rows(data, "items")
            .iter()
            .map(|item| (i(item, "item_id"), i(item, "count")))
            .collect()
    }
    fn launch_mail_ready(&self) -> Result<bool> {
        Ok(self.has_unlock("feature", MAILBOX_FEATURE)?
            || self.has_unlock("feature", REVELATION_FEATURE)?)
    }
    fn mail_receipt_exists(&self, source: &str) -> Result<bool> {
        Ok(self.db()?.query_row(
            "SELECT COUNT(*) FROM qy_reward_receipt WHERE role=?1 AND source=?2",
            params![self.role()?, source],
            |r| r.get::<_, i64>(0),
        )? > 0)
    }
    fn launch_mail_data(&self, mail: &LaunchMail, now: i64, mail_type: i64) -> Result<Value> {
        for &(item, count) in mail.items {
            let limit = self
                .content
                .item(item)
                .map(|def| i(def, "HoldLimit"))
                .unwrap_or(0);
            check(
                self.content.item(item).is_some() && count > 0 && count <= limit,
                "Launch mail attachment is unavailable",
            )?;
        }
        Ok(json!({
            "mail_id": mail.id,
            "important": true,
            "items": mail.items.iter().map(|(item, count)| json!({"item_id": item, "count": count})).collect::<Vec<_>>(),
            "open": false,
            "time": now,
            "template_id": 0,
            "has_rcv_attach": false,
            "type": mail_type,
            "expire_time": Self::mail_expire_time(now),
            "contents": [{
                "language": MAIL_LANGUAGE,
                "title": mail.title,
                "from": mail.sender,
                "content": mail.content
            }]
        }))
    }
    fn grant_mail_assets(&self, grants: &[(i64, i64)], source: &str) -> Result<Vec<Envelope>> {
        let mut split = Vec::new();
        for &(item, count) in grants {
            let mut left = count;
            while left > 0 {
                let chunk = left.min(MAIL_GRANT_CHUNK);
                split.push((item, chunk));
                left -= chunk;
            }
        }
        self.grant_assets(&split, source, self.mail_reason()?)
    }
    fn sync_launch_mail_scale(&self) -> Result<Vec<Value>> {
        let now = crate::now() as i64;
        let mail_type = self.mail_type_sys()?;
        let mut added = Vec::new();
        let mut held = std::collections::BTreeMap::<i64, i64>::new();
        for mail in LAUNCH_MAILS {
            let Some(mut data) = self.mail_row(mail.id)? else {
                continue;
            };
            if data["has_rcv_attach"] == true {
                for (item, count) in Self::mail_items(&data) {
                    *held.entry(item).or_default() += count;
                }
                continue;
            }
            data["items"] = json!(mail
                .items
                .iter()
                .map(|(item, count)| json!({"item_id": item, "count": count}))
                .collect::<Vec<_>>());
            if let Some(contents) = data.get_mut("contents").and_then(Value::as_array_mut) {
                for content in contents {
                    content["content"] = json!(mail.content);
                }
            }
            self.save_mail(&data)?;
            for &(item, count) in mail.items {
                *held.entry(item).or_default() += count;
            }
            added.push(data);
        }
        if self.mail_receipt_exists(LAUNCH_MAIL_TOPUP_SOURCE)? {
            return Ok(added);
        }
        if let Some(data) = self.mail_row(LAUNCH_MAIL_TOPUP_ID)? {
            for (item, count) in Self::mail_items(&data) {
                *held.entry(item).or_default() += count;
            }
        } else {
            let mut target = std::collections::BTreeMap::<i64, i64>::new();
            for mail in LAUNCH_MAILS {
                for &(item, count) in mail.items {
                    *target.entry(item).or_default() += count;
                }
            }
            let mut items = Vec::new();
            for (item, count) in target {
                let remain = count - held.get(&item).copied().unwrap_or(0);
                if remain <= 0 {
                    continue;
                }
                if let Some(def) = self.content.item(item)
                    && i(def, "HoldLimit") == 1
                    && self.owned(item)? >= 1
                {
                    continue;
                }
                items.push((item, remain));
            }
            if !items.is_empty() {
                let data = json!({
                    "mail_id": LAUNCH_MAIL_TOPUP_ID,
                    "important": true,
                    "items": items.iter().map(|(item, count)| json!({"item_id": item, "count": count})).collect::<Vec<_>>(),
                    "open": false,
                    "time": now,
                    "template_id": 0,
                    "has_rcv_attach": false,
                    "type": mail_type,
                    "expire_time": Self::mail_expire_time(now),
                    "contents": [{
                        "language": MAIL_LANGUAGE,
                        "title": "开局邮件补足",
                        "from": "白银之城运营组",
                        "content": "本地私服将开局邮件补足到官方档位的 80 倍。请在邮箱中领取，不会在发信时直接到账。"
                    }]
                });
                self.save_mail(&data)?;
                added.push(data);
            }
        }
        self.db()?.execute(
            "INSERT INTO qy_reward_receipt(role,source,reward,state,detail) VALUES(?1,?2,0,'granted',?3)",
            params![
                self.role()?,
                LAUNCH_MAIL_TOPUP_SOURCE,
                "Launch mail scaled to 80x official amounts; attachments are granted only when claimed"
            ],
        )?;
        Ok(added)
    }
    pub(super) fn deliver_launch_mail(&self) -> Result<Vec<Envelope>> {
        if !self.launch_mail_ready()? {
            return Ok(Vec::new());
        }
        let mut added = Vec::new();
        if !self.mail_receipt_exists(LAUNCH_MAIL_SOURCE)? {
            let now = crate::now() as i64;
            let mail_type = self.mail_type_sys()?;
            for mail in LAUNCH_MAILS {
                let data = self.launch_mail_data(mail, now, mail_type)?;
                self.save_mail(&data)?;
                added.push(data);
            }
            self.db()?.execute(
                "INSERT INTO qy_reward_receipt(role,source,reward,state,detail) VALUES(?1,?2,0,'granted',?3)",
                params![
                    self.role()?,
                    LAUNCH_MAIL_SOURCE,
                    "Local launch mailbox delivery; attachments are granted only when claimed"
                ],
            )?;
        }
        added.extend(self.sync_launch_mail_scale()?);
        if added.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![self.r(
            "SC_MAIL_ADD_DEL_NTF",
            json!({"add_mails": added, "del_mail_ids": []}),
        )?])
    }
    fn list_mails(&self, from_mail_id: i64, count: i64) -> Result<Vec<Value>> {
        let toward_newer = count < 0;
        let limit = if count == 0 || count == -1 {
            50
        } else {
            count.abs().min(100)
        };
        let stored = if toward_newer {
            query(
                self.db()?,
                "SELECT data FROM qy_mail WHERE role=?1 AND mail_id>?2 ORDER BY mail_id LIMIT ?3",
                params![self.role()?, from_mail_id, limit],
            )?
        } else if from_mail_id == 0 {
            query(
                self.db()?,
                "SELECT data FROM qy_mail WHERE role=?1 ORDER BY mail_id DESC LIMIT ?2",
                params![self.role()?, limit],
            )?
        } else {
            query(
                self.db()?,
                "SELECT data FROM qy_mail WHERE role=?1 AND mail_id<?2 ORDER BY mail_id DESC LIMIT ?3",
                params![self.role()?, from_mail_id, limit],
            )?
        };
        stored
            .iter()
            .map(|row| {
                let mut data = self.catalog().decode("msg.MailData", &blob(&row["data"])?)?;
                self.normalize_mail(&mut data)?;
                Ok(data)
            })
            .collect()
    }
    fn claim_mail(&self, mail_id: i64) -> Result<(i32, Vec<Envelope>)> {
        let Some(mut data) = self.mail_row(mail_id)? else {
            return Ok((self.invalid()?, Vec::new()));
        };
        if data["has_rcv_attach"] == true {
            return Ok((self.invalid()?, Vec::new()));
        }
        let items = Self::mail_items(&data);
        if items.is_empty() {
            data["has_rcv_attach"] = json!(true);
            data["open"] = json!(true);
            self.save_mail(&data)?;
            return Ok((0, Vec::new()));
        }
        let mut grants = Vec::new();
        for &(item, count) in &items {
            check(count > 0, "Mail attachment quantity invalid")?;
            if let Some(def) = self.content.item(item)
                && i(def, "HoldLimit") == 1
                && self.owned(item)? >= 1
            {
                continue;
            }
            grants.push((item, count));
        }
        let mut changes = if grants.is_empty() {
            Vec::new()
        } else {
            self.grant_mail_assets(&grants, &format!("mail:{mail_id}"))?
        };
        data["has_rcv_attach"] = json!(true);
        data["open"] = json!(true);
        self.save_mail(&data)?;
        Ok((0, changes.drain(..).collect()))
    }
    pub(super) fn mail(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        if !matches!(
            name,
            "CS_MAIL_GET_LIST"
                | "CS_MAIL_READ"
                | "CS_MAIL_RECV_ATTACHMENTS"
                | "CS_MAIL_DEL"
                | "CS_MAIL_DEL_ALL_READED"
                | "CS_MAIL_RECV_ALL_ATTACHMENTS"
        ) {
            return Ok(None);
        }
        let mut out = self.deliver_launch_mail()?;
        match name {
            "CS_MAIL_GET_LIST" => {
                let from_mail_id = i(r, "from_mail_id");
                let count = i(r, "count");
                let mails = self.list_mails(from_mail_id, count)?;
                out.push(self.r(
                    "SC_MAIL_GET_LIST",
                    json!({
                        "from_mail_id": from_mail_id,
                        "count": if count == 0 { mails.len() as i64 } else { count },
                        "mails": mails
                    }),
                )?);
            }
            "CS_MAIL_READ" => {
                let mail_id = i(r, "mail_id");
                let Some(mut data) = self.mail_row(mail_id)? else {
                    out.push(self.r(
                        "SC_MAIL_READ",
                        json!({"result": self.invalid()?, "mail_id": mail_id}),
                    )?);
                    return Ok(Some(out));
                };
                data["open"] = json!(true);
                self.save_mail(&data)?;
                out.push(self.r("SC_MAIL_READ", json!({"result": 0, "mail_id": mail_id}))?);
            }
            "CS_MAIL_RECV_ATTACHMENTS" => {
                let mail_id = i(r, "mail_id");
                let (result, changes) = self.claim_mail(mail_id)?;
                out.push(self.r(
                    "SC_MAIL_RECV_ATTACHMENTS",
                    json!({"result": result, "mail_id": mail_id}),
                )?);
                out.extend(changes);
            }
            "CS_MAIL_RECV_ALL_ATTACHMENTS" => {
                let ids = query(
                    self.db()?,
                    "SELECT mail_id FROM qy_mail WHERE role=?1 ORDER BY mail_id LIMIT 256",
                    [self.role()?],
                )?;
                let mut claimed = Vec::new();
                for row in ids {
                    let mail_id = i(&row, "mail_id");
                    let Some(data) = self.mail_row(mail_id)? else {
                        continue;
                    };
                    if data["has_rcv_attach"] == true {
                        continue;
                    }
                    let (result, changes) = self.claim_mail(mail_id)?;
                    if result == 0 {
                        claimed.push(mail_id);
                        out.extend(changes);
                    }
                }
                out.push(self.r(
                    "SC_MAIL_RECV_ALL_ATTACHMENTS",
                    json!({"result": 0, "mail_ids": claimed}),
                )?);
            }
            "CS_MAIL_DEL" => {
                let mail_id = i(r, "mail_id");
                let Some(data) = self.mail_row(mail_id)? else {
                    out.push(self.r(
                        "SC_MAIL_DEL",
                        json!({"result": self.invalid()?, "mail_id": mail_id}),
                    )?);
                    return Ok(Some(out));
                };
                if data["has_rcv_attach"] != true && !Self::mail_items(&data).is_empty() {
                    out.push(self.r(
                        "SC_MAIL_DEL",
                        json!({"result": self.invalid()?, "mail_id": mail_id}),
                    )?);
                    return Ok(Some(out));
                }
                self.db()?.execute(
                    "DELETE FROM qy_mail WHERE role=?1 AND mail_id=?2",
                    params![self.role()?, mail_id],
                )?;
                out.push(self.r("SC_MAIL_DEL", json!({"result": 0, "mail_id": mail_id}))?);
            }
            "CS_MAIL_DEL_ALL_READED" => {
                let stored = query(
                    self.db()?,
                    "SELECT mail_id, data FROM qy_mail WHERE role=?1 ORDER BY mail_id LIMIT 256",
                    [self.role()?],
                )?;
                let mut deleted = Vec::new();
                for row in stored {
                    let data = self.catalog().decode("msg.MailData", &blob(&row["data"])?)?;
                    if data["open"] == true
                        && (data["has_rcv_attach"] == true || Self::mail_items(&data).is_empty())
                    {
                        let mail_id = i(&row, "mail_id");
                        self.db()?.execute(
                            "DELETE FROM qy_mail WHERE role=?1 AND mail_id=?2",
                            params![self.role()?, mail_id],
                        )?;
                        deleted.push(mail_id);
                    }
                }
                out.push(self.r("SC_MAIL_DEL_ALL_READED", json!({"result": 0}))?);
                if !deleted.is_empty() {
                    out.push(self.r(
                        "SC_MAIL_ADD_DEL_NTF",
                        json!({"add_mails": [], "del_mail_ids": deleted}),
                    )?);
                }
            }
            _ => {}
        }
        Ok(Some(out))
    }
}
