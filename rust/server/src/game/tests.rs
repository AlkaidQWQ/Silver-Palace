use super::economy::numbers;
use super::*;
use crate::{accounts::TutorialMode, transport::Application};
use rusqlite::params;
struct TestGame {
    game: Game,
    _state: tempfile::TempDir,
}
#[test]
fn administration_caps_unlocks_and_menu_changes_preserve_story_and_are_repeatable() -> Result<()> {
    let mut env = TestGame::new()?;
    let before = env.game.task_data()?;
    env.reply(
        "CS_NEWBIE_GET_DATA_REQUEST",
        json!({}),
        "SC_NEWBIE_GET_DATA_RESPONSE",
    )?;
    env.reply("CS_ACHIEVEMENT_QUERY", json!({}), "SC_ACHIEVEMENT_QUERY")?;
    let revision = env.game.db()?.total_changes();
    env.game.admin_command("/give all characters")?;
    for command in [
        "/level max",
        "/character max",
        "/talent max",
        "/constellation max",
    ] {
        let result = env.game.admin_command(command)?;
        assert!(result.0.starts_with("Local admin:"));
    }
    assert!(!env.game.menu_updates(revision, &[])?.is_empty());
    let no_change = env.game.db()?.total_changes();
    assert!(env.game.menu_updates(no_change, &[])?.is_empty());
    for command in [
        "/level max",
        "/character max",
        "/talent max",
        "/constellation max",
    ] {
        assert!(env.game.admin_command(command)?.1.is_empty(), "{command}");
    }
    env.game.admin_command("/unlock all")?;
    let role = env.game.role()?;
    let savepoints: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_savepoint WHERE role=?1",
        [role],
        |r| r.get(0),
    )?;
    let expected = rows(
        &env.game.content.systems["tables"],
        "p_functionalnpctable_main",
    )
    .iter()
    .filter(|r| {
        i(r, "Type")
            == i(
                &env.game.content.systems["enums"]["FunctionalNPCType"],
                "SavePoint",
            )
    })
    .count();
    assert!(expected > 0);
    assert_eq!(savepoints, expected as i64);
    assert_eq!(env.game.task_data()?, before);
    let cases = env.game.cases("CS_CASE_DATA", &json!({}))?.unwrap();
    let case_type = env.game.catalog().command_type(cases[0].command()?)?;
    let data = env.game.catalog().decode(case_type, &cases[0].body)?;
    assert_eq!(
        rows(&data, "processing_case").len(),
        env.game
            .content
            .table("case_mechanics", "p_casetable")
            .len()
    );
    let count = env.game.db()?.total_changes();
    env.game.admin_command("/unlock all")?;
    assert_eq!(env.game.db()?.total_changes(), count);
    assert_eq!(env.game.task_data()?, before);
    Ok(())
}
#[test]
fn console_command_runs_bot_commands_offline_and_mirrors_chat() -> Result<()> {
    let state = tempfile::tempdir()?;
    let data = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../server");
    let accounts = Arc::new(Accounts::open(state.path(), data.join("schema.sql"))?);
    let content = Arc::new(Content::load(&data, accounts.seeds.clone())?);
    let login = accounts.login("console-tests", "test-password", TutorialMode::Skip)?;
    assert_eq!(accounts.find("Console-Tests")?.id, login.account.id);
    assert!(accounts.find("missing-account").is_err());
    let reply = Game::console_command(
        accounts.clone(),
        content.clone(),
        login.account.clone(),
        "/wallet",
    )?;
    assert!(reply.starts_with("Wallet:"));
    let reply = Game::console_command(
        accounts.clone(),
        content.clone(),
        login.account.clone(),
        "/quest list",
    )?;
    assert!(reply.starts_with("Active quests:"));
    let reply = Game::console_command(
        accounts.clone(),
        content.clone(),
        login.account.clone(),
        "/give abc 5",
    )?;
    assert!(
        reply.contains("not a bounded nonnegative integer"),
        "{reply}"
    );
    assert!(
        Game::console_command(accounts.clone(), content, login.account.clone(), "wallet").is_err()
    );
    let db = accounts.profile(&login.account)?;
    let mine: i64 = db.query_row(
        "SELECT COUNT(*) FROM offline_chat_message WHERE role=?1 AND sender=?1 AND receiver=1",
        [login.account.role_id],
        |r| r.get(0),
    )?;
    assert_eq!(mine, 3);
    let bot: i64 = db.query_row(
        "SELECT COUNT(*) FROM offline_chat_message WHERE role=?1 AND sender=1 AND sender<>receiver",
        [login.account.role_id],
        |r| r.get(0),
    )?;
    assert_eq!(bot, 3);
    Ok(())
}
#[test]
fn console_instance_commands_grant_and_validate() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    let reply = env.game.admin_command("/motive 12051001 80 7 5")?.0;
    assert!(reply.contains("Granted motive 12051001"), "{reply}");
    let rejected = env
        .game
        .admin_command("/motive 12051001 1 9 1")
        .expect_err("out-of-cap break must be rejected");
    assert!(
        rejected.to_string().contains("exceeds the authored cap"),
        "{rejected}"
    );
    let reply = env
        .game
        .admin_command("/epiphany 72805175 refine 3 enchant 1 2 enchant 2 4")?
        .0;
    assert!(reply.contains("Granted epiphany"), "{reply}");
    let reply = env.game.admin_command("/implement 71201011 refine 2")?.0;
    assert!(reply.contains("Granted implement"), "{reply}");
    let reply = env.game.admin_command("/suit 1")?.0;
    assert!(reply.contains("Granted suit 1"), "{reply}");
    let reply = env.game.admin_command("/give 11041001 1")?.0;
    assert!(reply.contains("Granted item 11041001"), "{reply}");
    let reply = env.game.admin_command("/charset 1001 level 30")?.0;
    assert!(reply.contains("set to level 30"), "{reply}");
    let reply = env.game.admin_command("/charset 1001 talents")?.0;
    assert!(reply.contains("updated"), "{reply}");
    let reply = env.game.admin_command("/charset 1001 constellation")?.0;
    assert!(reply.contains("updated"), "{reply}");
    let motives: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_motive WHERE role=?1",
        [role],
        |r| r.get(0),
    )?;
    assert_eq!(motives, 1);
    let equipment: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_equipment WHERE role=?1",
        [role],
        |r| r.get(0),
    )?;
    assert!(equipment >= 6, "{equipment}");
    let level: i64 = env.game.db()?.query_row(
        "SELECT level FROM qy_character WHERE character=1001 AND role=?1",
        [role],
        |r| r.get(0),
    )?;
    assert_eq!(level, 30);
    Ok(())
}
#[test]
fn delayed_position_packets_during_map_loading_do_not_persist_or_disconnect() -> Result<()> {
    let mut env = TestGame::new()?;
    env.game.phase = Phase::MapReady;
    let before = query(env.game.db()?, "SELECT * FROM offline_position", [])?;
    assert!(
        env.call(
            "CS_LOCATION_SYNC",
            json!({"map_id":205001001001i64,"location":{"x":100,"y":200,"z":300}})
        )?
        .is_empty()
    );
    assert_eq!(
        query(env.game.db()?, "SELECT * FROM offline_position", [])?,
        before
    );
    assert_eq!(env.game.phase, Phase::MapReady);
    Ok(())
}
#[test]
fn interrupted_encounter_replays_only_its_authored_checkpoint_interval() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.quest_begin(1, 10001)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=1000186 WHERE role=?1 AND type=1 AND task=10001",
        [role],
    )?;
    for action in [100017000i64, 100017700, 100017601, 100018000, 100018300] {
        env.game.db()?.execute(
            "INSERT INTO offline_quest_action VALUES(?1,1,10001,?2,1)",
            params![role, action],
        )?;
    }
    assert_eq!(env.game.recover_interrupted_battles()?, 1);
    assert_eq!(
        env.game.quest(1, 10001)?.unwrap().0["current_step"]["step_id"],
        1000177
    );
    assert_eq!(
        query(
            env.game.db()?,
            "SELECT action FROM offline_quest_action WHERE role=?1",
            [role]
        )?
        .iter()
        .map(|r| i(r, "action"))
        .collect::<Vec<_>>(),
        vec![100017000]
    );
    assert_eq!(env.game.recover_interrupted_battles()?, 0);
    Ok(())
}
impl TestGame {
    fn reply(&mut self, name: &str, fields: Value, response: &str) -> Result<Value> {
        let request = self.game.catalog().reply(name, &fields)?;
        let replies = self.game.process(request, 123456789, 31214)?;
        let id = self.game.catalog().ids[response];
        let e = replies
            .iter()
            .find(|e| e.command().ok() == Some(id))
            .context("Expected native reply missing")?;
        self.game
            .catalog()
            .decode(self.game.catalog().command_type(id)?, &e.body)
    }
    fn new() -> Result<Self> {
        let state = tempfile::tempdir()?;
        let data = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../server");
        let accounts = Arc::new(Accounts::open(state.path(), data.join("schema.sql"))?);
        let content = Arc::new(Content::load(&data, accounts.seeds.clone())?);
        let login = accounts.login("native-tests", "test-password", TutorialMode::Skip)?;
        let mut game = Game::new(
            accounts.clone(),
            content,
            Arc::new(tokio::sync::Semaphore::new(4)),
        );
        game.db = Some(accounts.profile(&login.account)?);
        game.account = Some(login.account);
        game.map = 100001001001;
        game.phase = Phase::Entered;
        game.initialize_economy()?;
        Ok(Self {
            game,
            _state: state,
        })
    }
    fn call(&mut self, name: &str, fields: Value) -> Result<Vec<Value>> {
        let request = self.game.catalog().reply(name, &fields)?;
        let replies = self.game.process(request, 123456789, 31214)?;
        replies
            .iter()
            .map(|e| {
                self.game
                    .catalog()
                    .decode(self.game.catalog().command_type(e.command()?)?, &e.body)
            })
            .collect()
    }
}

#[test]
fn combat_registration_encrypted_rows_and_logout_cleanup_follow_native_identity() -> Result<()> {
    let mut env = TestGame::new()?;
    let field = i(
        &env.game
            .content
            .table("catalog", "c_battlefieldsystemtable")[0],
        "ID",
    );
    let invalid = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_INVALID")?;
    let max = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_MAX")?;
    let kind = *env.game.catalog().enums["msg.EBattleType"]
        .values()
        .filter(|v| **v > invalid && **v < max)
        .min()
        .unwrap();
    let source = env
        .game
        .content
        .enum_value("EnmMonsterFromType", "EMONSTER_FROM_INVALID")?;
    let request = json!({"battle_type":kind,"battle_field_id":field,"battle_inst_id":0,"monster_from_type":source,"battle_play_id":1});
    let first = env.reply("CS_ENTER_BATTLE", request.clone(), "SC_ENTER_BATTLE")?;
    assert_eq!(first["ret"], 0);
    let uid = first["battle_uid"].as_u64().unwrap();
    let repeated = env.reply("CS_ENTER_BATTLE", request, "SC_ENTER_BATTLE")?;
    assert_eq!(first, repeated);
    let data = env.reply(
        "CS_GET_BATTLE_DATA_REQ",
        json!({"battle_key":1,"play_data":{"type":1,"id":2,"attr_ids":[15]}}),
        "SC_GET_BATTLE_DATA_RSP",
    )?;
    assert_eq!(data["result"], 0);
    let cipher = blob(&data["data"][0]["data"])?;
    let plaintext = super::battle_codec::decrypt(env.game.role()? as u64, 1, 15, &cipher)?;
    let row = super::battle_codec::decode_row(&plaintext)?;
    assert_eq!(row["AttributeID"], 15);
    assert_eq!(row["MAXHP"], 7000);
    assert_ne!(
        env.reply(
            "CS_GET_BATTLE_DATA_REQ",
            json!({"battle_key":1,"play_data":{"type":1,"id":3,"attr_ids":[15]}}),
            "SC_GET_BATTLE_DATA_RSP"
        )?["result"],
        0
    );
    let result = env
        .game
        .content
        .enum_value("EBattleResultType", "ENM_BATTLE_RESULT_TYPE_FORCE_FAIL")?;
    let mut leave = json!({"battle_uid":uid,"battle_type":kind,"battle_field_id":field,"battle_inst_id":0,"monster_from_type":source,"battle_play_id":2,"battle_result":result});
    assert_ne!(
        env.reply("CS_LEAVE_BATTLE", leave.clone(), "SC_LEAVE_BATTLE")?["ret"],
        0
    );
    leave["battle_play_id"] = json!(1);
    assert_eq!(
        env.reply("CS_LEAVE_BATTLE", leave.clone(), "SC_LEAVE_BATTLE")?["ret"],
        0
    );
    assert_ne!(
        env.reply("CS_LEAVE_BATTLE", leave, "SC_LEAVE_BATTLE")?["ret"],
        0
    );
    let role = env.game.role()?;
    assert_eq!(
        env.call("CS_REQ_ROLE_LOGOUT", json!({"role_id":role}))?[0]["result"],
        0
    );
    assert!(
        env.reply(
            "CS_ALL_BATTLE_DATA_REQ",
            json!({}),
            "SC_ALL_BATTLE_DATA_RSP"
        )?
        .get("entries")
        .is_none()
    );
    Ok(())
}

#[test]
fn temporary_story_team_uses_verified_profiles_and_preserves_owned_characters() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    let owned_before = env.game.characters()?.len();
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.quest_begin(1, 10001)?;
    env.game.map = 205001001001;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=1000186,activated=1 WHERE role=?1 AND type=1 AND task=10001",
        [role],
    )?;
    let kind = env
        .game
        .content
        .enum_value("EnmTmpTeamType", "ENM_TMP_TEAM_TYPE_WORLD")?;
    let source = json!({"src":100010135u64,"src_ext":1});
    let request = json!({"team_type":kind,"team_src":source});
    let reply = env.reply(
        "CS_SET_TMP_TEAM_REQ",
        request.clone(),
        "SC_SET_TMP_TEAM_RSP",
    )?;
    assert_eq!(reply["result"], 0);
    let members = &reply["cur_team"]["team_data"]["member_data"];
    assert_eq!(members.as_array().unwrap().len(), 2);
    assert_eq!(members[0]["character_id"], 1002);
    assert_eq!(members[1]["character_id"], 1001);
    let repeated = env.reply("CS_SET_TMP_TEAM_REQ", request, "SC_SET_TMP_TEAM_RSP")?;
    assert_eq!(repeated["cur_team"]["team_data"]["member_data"], *members);
    let ids = members
        .as_array()
        .unwrap()
        .iter()
        .map(|m| i(m, "inst_id"))
        .collect::<Vec<_>>();
    let attributes = env.reply(
        "CS_OUTSIDE_ATTRIB_QUERY",
        json!({"inst_id":ids}),
        "SC_OUTSIDE_ATTRIB_QUERY",
    )?;
    assert_eq!(attributes["result"], 0);
    assert_eq!(attributes["data"].as_array().unwrap().len(), 2);
    assert_eq!(
        env.reply(
            "CS_CHARACTER_SWITCH_MEMBER",
            json!({"member_slot":2}),
            "SC_CHARACTER_SWITCH_MEMBER"
        )?["result"],
        0
    );
    assert_eq!(
        env.reply(
            "CS_CHARACTER_CUR_TEAM_REQ",
            json!({}),
            "SC_CHARACTER_CUR_TEAM_RSP"
        )?["cur_team"]["using_member_slot"],
        2
    );
    assert_ne!(
        env.reply(
            "CS_CHARACTER_SWITCH_TEAM",
            json!({"team_id":1}),
            "SC_CHARACTER_SWITCH_TEAM"
        )?["result"],
        0
    );
    assert_eq!(
        env.reply("CS_SET_TMP_TEAM_REQ", json!({}), "SC_SET_TMP_TEAM_RSP")?["result"],
        0
    );
    assert_eq!(env.game.characters()?.len(), owned_before);
    assert!(env.game.temporary.characters.is_empty());
    Ok(())
}

#[test]
fn authored_map_arrival_commits_only_after_confirmation_and_retires_temporary_team() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.quest_begin(1, 10001)?;
    env.game.map = 205001001001;
    env.game
        .db()?
        .execute("UPDATE qy_player SET map=205001001001 WHERE id=?1", [role])?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=1000195,activated=1 WHERE role=?1 AND type=1 AND task=10001",
        [role],
    )?;
    for action in [100018600i64, 100019500, 100019501, 100019502, 100019503] {
        env.game.db()?.execute(
            "INSERT INTO offline_quest_action VALUES(?1,1,10001,?2,1)",
            params![role, action],
        )?;
    }
    let target = 211001001001i64;
    let map = json!({"role_id":role,"map_id":target});
    let rejected = env.reply("CS_FIN_ENTER_MAP", map.clone(), "SC_FIN_ENTER_MAP")?;
    assert_ne!(rejected["result"], 0);
    let pending = env.reply(
        "CS_TASK_ACTION_UPDATE",
        json!({"task_type":1,"action_id":100019504i64,"progress":1}),
        "SC_TASK_ACTION_UPDATE",
    )?;
    assert_eq!(pending["progress"], 0);
    assert!(!env.game.quest(1, 10001)?.unwrap().1);
    assert_eq!(
        env.reply("CS_ENTER_MAP", map.clone(), "SC_ENTER_MAP")?["result"],
        0
    );
    let saved: i64 =
        env.game
            .db()?
            .query_row("SELECT map FROM qy_player WHERE id=?1", [role], |r| {
                r.get(0)
            })?;
    assert_eq!(saved, 205001001001);
    assert!(!env.game.quest(1, 10001)?.unwrap().1);
    let finished = env.reply("CS_FIN_ENTER_MAP", map, "SC_FIN_ENTER_MAP")?;
    assert_eq!(finished["result"], 0);
    assert!(env.game.quest(1, 10001)?.unwrap().1);
    assert_eq!(
        env.game.quest(1, 11001)?.unwrap().0["current_step"]["step_id"],
        1100140
    );
    assert!(
        finished["task_data"]["finished_tasks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|q| q["task_id"] == 10001)
    );
    assert_eq!(
        env.game
            .db()?
            .query_row("SELECT map FROM qy_player WHERE id=?1", [role], |r| r
                .get::<_, i64>(0))?,
        target
    );
    Ok(())
}

#[test]
fn early_parallel_exit_restores_immutable_position_and_rejects_stale_coordinates() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    let city = 100001001001i64;
    let mind = 212001001001i64;
    env.game.db()?.execute("UPDATE offline_quest SET step=11002008,activated=1 WHERE role=?1 AND type=1 AND task=11002",[role])?;
    let source = json!({"x":154767,"y":39095,"z":32214});
    env.call("CS_LOCATION_SYNC", json!({"map_id":city,"location":source}))?;
    let no_use = env
        .game
        .content
        .enum_value("EnmReturnPos", "ENM_RETURN_POS_NO_USE")?;
    assert_eq!(
        env.reply(
            "CS_ENTER_MAP",
            json!({"role_id":role,"map_id":mind,"next_return_pos":no_use}),
            "SC_ENTER_MAP"
        )?["result"],
        0
    );
    assert_eq!(
        env.reply(
            "CS_FIN_ENTER_MAP",
            json!({"role_id":role,"map_id":mind}),
            "SC_FIN_ENTER_MAP"
        )?["result"],
        0
    );
    env.game.quest_begin(1, 91001)?;
    env.game.db()?.execute("UPDATE offline_quest SET step=91001006,activated=1 WHERE role=?1 AND type=1 AND task=91001",[role])?;
    env.game.db()?.execute(
        "UPDATE offline_position SET x=100,y=200,z=300 WHERE role=?1 AND map=?2",
        params![role, city],
    )?;
    let back = env.reply(
        "CS_ENTER_MAP",
        json!({"role_id":role,"map_id":city}),
        "SC_MAP_READY_NTF",
    )?;
    assert_eq!(back["last_logout_location"]["x"], 154767);
    let finished = env.reply(
        "CS_FIN_ENTER_MAP",
        json!({"role_id":role,"map_id":city}),
        "SC_FIN_ENTER_MAP",
    )?;
    assert_eq!(finished["last_logout_location"]["x"], 154767);
    env.call(
        "CS_LOCATION_SYNC",
        json!({"map_id":city,"location":{"x":100,"y":200,"z":300}}),
    )?;
    assert!(
        !env.game
            .feature_bytes(&format!("parallel_return_{role}"))?
            .is_empty()
    );
    env.call(
        "CS_LOCATION_SYNC",
        json!({"map_id":100001001002i64,"location":source}),
    )?;
    assert!(
        env.game
            .feature_bytes(&format!("parallel_return_{role}"))?
            .is_empty()
    );
    assert_eq!(
        env.reply(
            "CS_ENTER_MAP",
            json!({"role_id":role,"map_id":mind}),
            "SC_ENTER_MAP"
        )?["result"],
        0
    );
    Ok(())
}
#[test]
fn case_ownership_clues_and_failed_compound_effect_are_durable() -> Result<()> {
    let mut env = TestGame::new()?;
    let game = &env.game;
    let unlock_msgs = game.case_unlock(1002)?;
    assert!(!unlock_msgs.is_empty());
    assert!(game.case_finished_stage(1002, 1002102)?);
    assert!(game.case_grant_clue(1002201)?.len() == 1);
    assert!(game.case_has_clue(1002201)?);
    assert!(game.case_grant_clue(1002201)?.is_empty());
    assert!(game.case_unlock(1002)?.is_empty());
    let before = query(game.db()?, "SELECT * FROM qy_case ORDER BY id", [])?;
    let failed: Result<()> = game.economic_tx(|| {
        game.case_unlock(4003)?;
        game.case_grant_clue(i64::MAX)?;
        Ok(())
    });
    assert!(failed.is_err());
    assert_eq!(
        before,
        query(game.db()?, "SELECT * FROM qy_case ORDER BY id", [])?
    );
    let data = env.call("CS_CASE_DATA", json!({}))?;
    assert_eq!(data[0]["processing_case"].as_array().unwrap().len(), 1);
    assert_eq!(
        data[0]["processing_case"][0]["clue_status"][0]["clue_id"],
        1002201
    );
    let invalid = env.call(
        "CS_CASE_CLUE_PUT",
        json!({"clues":[{"clue_id":1002201,"node_id":u32::MAX}]}),
    )?;
    assert_ne!(invalid[0]["result"], 0);
    assert_eq!(
        before,
        query(env.game.db()?, "SELECT * FROM qy_case ORDER BY id", [])?
    );
    // Single-node CluePutType=1 clues accept node_id=0 by resolving their sole authored UI node.
    let put_zero = env.call(
        "CS_CASE_CLUE_PUT",
        json!({"clues":[{"clue_id":1002201,"node_id":0}]}),
    )?;
    assert_eq!(put_zero[0]["result"], 0);
    assert_eq!(i(&put_zero[0]["clues"][0], "node_id"), 1002201);
    env.game.case_grant_clue(1002202)?;
    env.game.case_grant_clue(1002203)?;
    let (msg, _) = env.game.admin_command("/case put 1002")?;
    assert!(msg.contains("placed 2"), "{msg}");
    assert!(env.game.case_finished_stage(1002, 1002103)?);
    env.game.case_hide(1002)?;
    let hidden = env.call("CS_CASE_DATA", json!({}))?;
    assert!(hidden[0].get("processing_case").is_none());
    env.game.case_unlock(1002)?;
    assert!(env.game.case_has_clue(1002201)?);
    Ok(())
}

#[test]
fn native_bot_bulk_grant_is_idempotent_and_all_new_menu_queries_encode() -> Result<()> {
    let mut env = TestGame::new()?;
    let request = json!({"peer_role_id":1,"msg_type":1,"content":"/give all"});
    let replies = env.call("CS_CHAT_SEND_MSG", request.clone())?;
    assert_eq!(replies[0]["result"], 0);
    let text = replies
        .iter()
        .rev()
        .find_map(|r| r["msg"]["content"].as_str())
        .unwrap();
    assert!(text.contains("item IDs updated"), "{text}");
    let before = env
        .game
        .db()?
        .query_row("SELECT COUNT(*) FROM qy_asset_audit", [], |r| {
            r.get::<_, i64>(0)
        })?;
    let repeated = env.call("CS_CHAT_SEND_MSG", request)?;
    let text = repeated.last().unwrap()["msg"]["content"].as_str().unwrap();
    assert!(text.contains("0 item IDs updated"), "{text}");
    assert_eq!(
        before,
        env.game
            .db()?
            .query_row("SELECT COUNT(*) FROM qy_asset_audit", [], |r| r
                .get::<_, i64>(0))?
    );
    for name in [
        "CS_PROFILE_FULL_DATA_REQ",
        "CS_VEHICLE_DATA_REQ",
        "CS_VEHICLE_HORSE_PARAM_REQ",
        "CS_FURNITURE_GET_INVENTORY_REQ",
        "CS_SILVER_CREATURE_REQ",
        "CS_TALENT_QUERY",
        "CS_CONSTELLATION_QUERY_REQ",
        "CS_WORLD_SKILL_TREE_DATA_REQ",
        "CS_CHARACTER_TEAMS",
        "CS_CHARACTER_CUR_TEAM_REQ",
        "CS_COMPOSE_GET_RECIPES",
        "CS_REQ_GUIDE_INFO",
        "CS_REQ_AFFINITY_INFO",
        "CS_ITEM_BAG_GET_LIST",
        "CS_EQUIPMENT_DATA",
        "CS_MOTIVE_QUERY",
    ] {
        let response = env.call(name, json!({}))?;
        assert_eq!(response[0]["result"], 0, "{name}");
    }
    let owned = env.game.characters()?;
    assert!(owned.len() > 1);
    let uid = i(&owned[0], "inst_id");
    assert_eq!(
        env.call("CS_OUTSIDE_ATTRIB_QUERY", json!({"inst_id":[uid]}))?[0]["result"],
        0
    );
    let types = env
        .game
        .content
        .table("menus", "c_newstoretable")
        .iter()
        .map(|r| i(r, "ChargeType"))
        .collect::<HashSet<_>>();
    for kind in types {
        assert_eq!(
            env.call("CS_STORE_GOODS_LIST_REQ", json!({"charge_type":kind}))?[0]["result"],
            0
        );
    }
    assert_eq!(
        env.call(
            "CS_CHARACTER_UPDATE_TEAM_NAME",
            json!({"team_id":1,"name":"Test Team"})
        )?[0]["result"],
        0
    );
    let no_points = env.game.content.table("menus", "p_worldskilltreenodetable")[0].clone();
    let _ = env.call(
        "CS_WORLD_SKILL_TREE_UPGRADE_NODE_REQ",
        json!({"node_id":i(&no_points,"ID"),"tree_type":i(&no_points,"TreeType")}),
    )?;
    assert_eq!(
        query(env.game.db()?, "PRAGMA foreign_key_check", [])?.len(),
        0
    );
    Ok(())
}
#[test]
fn authored_letters_require_read_and_matching_reply_before_quest_progress() -> Result<()> {
    let mut env = TestGame::new()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    assert_ne!(
        env.call("CS_LETTER_READ_REQ", json!({"letter_id":31150009}))?[0]["result"],
        0
    );
    env.game.quest_begin(1, 111001)?;
    let delivered = env.game.deliver_letters()?;
    assert!(
        delivered
            .iter()
            .any(|e| e.command().ok() == env.game.catalog().ids.get("SC_LETTER_RECV_NTF").copied())
    );
    assert!(env.game.deliver_letters()?.is_empty());
    assert_ne!(
        env.call(
            "CS_LETTER_REPLY_REQ",
            json!({"letter_id":31150009,"option_id":46001})
        )?[0]["result"],
        0
    );
    assert_eq!(
        env.call("CS_LETTER_READ_REQ", json!({"letter_id":31150009}))?[0]["result"],
        0
    );
    assert!(!env.game.letter_condition(31150009, Some(0))?);
    assert_ne!(
        env.call(
            "CS_LETTER_REPLY_REQ",
            json!({"letter_id":31150009,"option_id":6001})
        )?[0]["result"],
        0
    );
    let request = json!({"letter_id":31150009,"option_id":46001});
    assert_eq!(
        env.call("CS_LETTER_REPLY_REQ", request.clone())?[0]["result"],
        0
    );
    assert!(env.game.letter_condition(31150009, Some(46001))?);
    let before = query(env.game.db()?, "SELECT * FROM qy_letter ORDER BY id", [])?;
    assert_eq!(env.call("CS_LETTER_REPLY_REQ", request)?[0]["result"], 0);
    assert_eq!(
        before,
        query(env.game.db()?, "SELECT * FROM qy_letter ORDER BY id", [])?
    );
    env.game.quest_pump()?;
    assert_eq!(
        env.game.db()?.query_row(
            "SELECT progress FROM offline_quest_action WHERE role=?1 AND action=11100100101",
            [env.game.role()?],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    Ok(())
}
#[test]
fn quest_gift_quota_is_prepared_before_its_interaction_signal_and_never_reissued() -> Result<()> {
    let mut env = TestGame::new()?;
    let row = env
        .game
        .content
        .actions
        .iter()
        .find(|(_, a)| i(a, "server_target_type") == 53)
        .context("Authored gift quota action missing")?;
    let (kind, action) = *row.0;
    let definition = row.1.clone();
    let step = i(&definition, "origin_step");
    let task = i(
        env.game.content.steps.get(&(kind, step)).unwrap(),
        "origin_task_id",
    );
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.quest_begin(kind, task)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=?1,activated=1 WHERE role=?2 AND type=?3 AND task=?4",
        params![step, env.game.role()?, kind, task],
    )?;
    let authored_map = i(&definition, "MapID");
    if authored_map != 0 {
        env.game.map = env
            .game
            .content
            .maps
            .values()
            .find(|m| i(m, "ID") == authored_map || i(m, "WorldID") == authored_map)
            .context("Gift world missing")?["ID"]
            .as_i64()
            .unwrap();
    }
    env.game.quest_pump()?;
    let before = query(env.game.db()?, "SELECT * FROM qy_affinity_task_gift", [])?;
    assert_eq!(before.len(), 1);
    assert_eq!(before[0]["action"], action);
    assert_eq!(before[0]["given"], 0);
    env.game.quest_pump()?;
    assert_eq!(
        before,
        query(env.game.db()?, "SELECT * FROM qy_affinity_task_gift", [])?
    );
    assert!(
        !env.game
            .affinity_has_gift(kind, task, i(&before[0], "character"))?
    );
    let reply = env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    assert_eq!(reply[0]["result"], 0);
    assert!(
        !reply[0]["task_gift_quota_list"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    Ok(())
}
#[test]
fn book_read_and_platform_guide_actions_complete_only_from_persisted_state() -> Result<()> {
    let mut env = TestGame::new()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    let (kind, action, definition) = {
        let ((k, id), a) = env
            .game
            .content
            .actions
            .iter()
            .find(|(_, a)| i(a, "server_target_type") == 27 && a["server_param1"] == "21700014")
            .context("Authored book action missing")?;
        (*k, *id, a.clone())
    };
    let step = i(&definition, "origin_step");
    let task = i(
        env.game
            .content
            .steps
            .get(&(kind, step))
            .context("Book step missing")?,
        "origin_task_id",
    );
    env.game.quest_begin(kind, task)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=?1,activated=1 WHERE role=?2 AND type=?3 AND task=?4",
        params![step, env.game.role()?, kind, task],
    )?;
    env.game.quest_pump()?;
    assert!(query(env.game.db()?,"SELECT 1 AS present FROM offline_quest_action WHERE role=?1 AND type=?2 AND task=?3 AND action=?4",params![env.game.role()?,kind,task,action])?.is_empty());
    env.game.db()?.execute(
        "INSERT INTO offline_inventory VALUES(?1,?2,1) ON CONFLICT(role,item) DO UPDATE SET count=excluded.count",
        params![env.game.role()?, 21700014],
    )?;
    assert_eq!(
        env.call(
            "CS_URBAN_MEMORY_READ_BOOK_REQUEST",
            json!({"book_item_id":21700014})
        )?[0]["result"],
        0
    );
    env.game.quest_pump()?;
    assert_eq!(
        query(
            env.game.db()?,
            "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=?2 AND task=?3 AND action=?4",
            params![env.game.role()?, kind, task, action]
        )?[0]["progress"],
        1
    );

    let mut env = TestGame::new()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    let (kind, action, definition) = {
        let ((k, id), a) = env
            .game
            .content
            .actions
            .iter()
            .find(|(_, a)| i(a, "server_target_type") == 51 && a["server_param1"] == "20002")
            .context("Authored guide action missing")?;
        (*k, *id, a.clone())
    };
    let step = i(&definition, "origin_step");
    let task = i(
        env.game
            .content
            .steps
            .get(&(kind, step))
            .context("Guide step missing")?,
        "origin_task_id",
    );
    env.game
        .db()?
        .execute("DELETE FROM qy_guide_state WHERE guide=20002", [])?;
    env.game.quest_begin(kind, task)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=?1,activated=1 WHERE role=?2 AND type=?3 AND task=?4",
        params![step, env.game.role()?, kind, task],
    )?;
    env.game.quest_pump()?;
    assert!(query(env.game.db()?,"SELECT 1 AS present FROM offline_quest_action WHERE role=?1 AND type=?2 AND task=?3 AND action=?4",params![env.game.role()?,kind,task,action])?.is_empty());
    assert_eq!(
        env.call(
            "CS_ROOKIE_GUIDE_STEP_COMPLETE_REQ",
            json!({"guide_id":20002,"step_id":0})
        )?[0]["result"],
        0
    );
    env.game.quest_pump()?;
    assert_eq!(
        query(
            env.game.db()?,
            "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=?2 AND task=?3 AND action=?4",
            params![env.game.role()?, kind, task, action]
        )?[0]["progress"],
        1
    );
    Ok(())
}
#[test]
fn skip_profile_starts_at_authored_city_spawn_and_activation_begins_target_task() -> Result<()> {
    let env = TestGame::new()?;
    let policy: Value = serde_json::from_slice(&std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../server/profile-defaults.json"),
    )?)?;
    let spawn = &policy["skip"]["spawn"];
    let stored = query(
        env.game.db()?,
        "SELECT x,y,z FROM offline_position WHERE role=?1 AND map=?2",
        params![env.game.role()?, i(spawn, "map_id")],
    )?;
    assert_eq!(stored.len(), 1);
    assert_eq!(i(&stored[0], "x"), i(spawn, "x"));
    assert_eq!(i(&stored[0], "y"), i(spawn, "y"));
    assert_eq!(i(&stored[0], "z"), i(spawn, "z"));

    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    let (kind, action, definition) = {
        let ((k, id), a) = env
            .game
            .content
            .actions
            .iter()
            .find(|(_, a)| i(a, "server_target_type") == 54 && a["server_param1"] == "70117")
            .context("Authored activation action missing")?;
        (*k, *id, a.clone())
    };
    let step = i(&definition, "origin_step");
    let task = i(
        env.game
            .content
            .steps
            .get(&(kind, step))
            .context("Activation step missing")?,
        "origin_task_id",
    );
    env.game.quest_begin(kind, task)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=?1,activated=1 WHERE role=?2 AND type=?3 AND task=?4",
        params![step, env.game.role()?, kind, task],
    )?;
    assert!(env.game.quest(1, 70117)?.is_none());
    env.game.quest_pump()?;
    assert!(env.game.quest(1, 70117)?.is_some());
    assert_eq!(
        query(
            env.game.db()?,
            "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=?2 AND task=?3 AND action=?4",
            params![env.game.role()?, kind, task, action]
        )?[0]["progress"],
        1
    );
    Ok(())
}
#[test]
fn skip_profile_starts_the_subquests_mainline_steps_wait_on() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    for (task, step) in [(91001i64, 91001001i64), (91003, 91003001)] {
        let row = query(
            env.game.db()?,
            "SELECT step,activated,finished FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
            params![role, task],
        )?;
        assert_eq!(row.len(), 1, "follow-up task {task} missing");
        assert_eq!(i(&row[0], "step"), step);
        assert_eq!(i(&row[0], "activated"), 1);
        assert_eq!(i(&row[0], "finished"), 0);
    }
    for skipped in [41014i64, 99972, 111002] {
        assert!(
            query(
                env.game.db()?,
                "SELECT 1 AS present FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
                params![role, skipped],
            )?
            .is_empty(),
            "unwaited tutorial or helper task {skipped} should not be auto-started"
        );
    }
    // Entering the mind-space map settles the arrival step of the freshly started 91001.
    env.game.settle_quest_map(212001001001)?;
    let row = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=91001",
        [role],
    )?;
    assert_eq!(i(&row[0], "step"), 91001002);
    Ok(())
}
#[test]
fn buff_shop_serves_authored_goods_and_shop_order_step_completes_on_purchase() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,11003,11003040,1,0)",
        [role],
    )?;

    let served = env.call("CS_SHOP_GOODS", json!({"shop_id": 202}))?;
    let reply = served.first().context("shop goods reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    let goods = rows(reply, "goods");
    assert_eq!(goods.len(), 6);
    assert!(goods.iter().all(|g| flag(g, "precond_met")));
    assert!(goods.iter().any(|g| i(g, "id") == 20100001));

    env.game.quest_pump()?;
    let step = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=11003",
        [role],
    )?;
    assert_eq!(
        i(&step[0], "step"),
        11003040,
        "order step must wait for a purchase"
    );

    env.game.db()?.execute(
        "INSERT INTO qy_wallet VALUES(?1,1,5000) ON CONFLICT(role,type) DO UPDATE SET amount=excluded.amount",
        [role],
    )?;
    let bought = env.call(
        "CS_SHOP_BUY",
        json!({"shop_id": 202, "goods": [{"id": 20100001, "num": 1}]}),
    )?;
    let result = bought
        .iter()
        .find(|r| r.get("shop_id").is_some())
        .context("shop buy reply missing")?;
    assert_eq!(i(result, "result"), 0);
    let coins = query(
        env.game.db()?,
        "SELECT amount FROM qy_wallet WHERE role=?1 AND type=1",
        [role],
    )?;
    assert_eq!(
        i(&coins[0], "amount"),
        4000,
        "buff-shop order must cost CostNum"
    );
    let bag = query(
        env.game.db()?,
        "SELECT COALESCE(SUM(count),0) AS count FROM offline_inventory WHERE role=?1 AND item=21207001",
        [role],
    )?;
    assert_eq!(
        i(&bag[0], "count"),
        0,
        "auto-use buff items are applied instead of stored"
    );
    let buffs = query(
        env.game.db()?,
        "SELECT buff FROM qy_buff WHERE role=?1 ORDER BY buff",
        [role],
    )?;
    assert_eq!(
        buffs.iter().map(|r| i(r, "buff")).collect::<Vec<_>>(),
        vec![130001, 150011],
        "buff shop purchase must apply the authored buffs"
    );

    env.game.quest_pump()?;
    let after = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=11003",
        [role],
    )?;
    assert_eq!(
        i(&after[0], "step"),
        1100305,
        "purchase must satisfy type 52"
    );
    Ok(())
}
#[test]
fn quest_reward_grants_currency_experience_and_materials() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    let (granted, _) = env.game.reward("quest:1:11002", 600002)?;
    assert!(granted);
    let coins = query(
        env.game.db()?,
        "SELECT amount FROM qy_wallet WHERE role=?1 AND type=1",
        [role],
    )?;
    // 80000 coins/diamonds 100 come from the two Skip checkpoint rewards.
    assert_eq!(i(&coins[0], "amount"), 120000);
    let diamonds = query(
        env.game.db()?,
        "SELECT amount FROM qy_wallet WHERE role=?1 AND type=3",
        [role],
    )?;
    assert_eq!(i(&diamonds[0], "amount"), 150);
    let prog = query(
        env.game.db()?,
        "SELECT level,exp FROM qy_progression WHERE role=?1",
        [role],
    )?;
    // Skip checkpoint rewards give 1600 exp (level 6, exp 100); this reward adds
    // 800 exp -> level 8 with 125 remainder.
    assert_eq!(i(&prog[0], "level"), 8);
    assert_eq!(i(&prog[0], "exp"), 125);
    for (item, count) in [(11201003i64, 15i64), (12240001, 15), (11401001, 3)] {
        let bag = query(
            env.game.db()?,
            "SELECT count FROM offline_inventory WHERE role=?1 AND item=?2",
            params![role, item],
        )?;
        assert_eq!(i(&bag[0], "count"), count, "item {item}");
    }
    Ok(())
}
#[test]
fn skip_profile_owns_story_character_granted_by_skipped_checkpoint_steps() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    let characters = query(
        env.game.db()?,
        "SELECT character,level FROM qy_character WHERE role=?1 ORDER BY character",
        [role],
    )?;
    assert!(
        characters
            .iter()
            .any(|r| i(r, "character") == 1006 && i(r, "level") == 1),
        "story companion 劳伦 must be seeded for a Skip profile"
    );
    assert_eq!(characters.len(), 2, "only protagonist and story companion");
    Ok(())
}

#[test]
fn start_battle_acknowledges_the_registered_encounter() -> Result<()> {
    let mut env = TestGame::new()?;
    let source = env
        .game
        .content
        .enum_value("EnmMonsterFromType", "EMONSTER_FROM_TASK")?;
    let kind = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_INVALID")?
        + 1;
    let entered = env.call(
        "CS_ENTER_BATTLE",
        json!({"battle_type":kind,"battle_field_id":1000104,"battle_inst_id":11110303,"monster_from_type":source,"battle_play_id":1100202402}),
    )?;
    let reply = entered.first().context("enter battle reply missing")?;
    assert_eq!(i(reply, "ret"), 0);
    let uid = reply["battle_uid"].as_u64().context("battle uid missing")?;
    let started = env.call(
        "CS_START_BATTLE",
        json!({"battle_uid":uid,"battle_type":kind,"battle_field_id":1000104,"battle_key":0}),
    )?;
    assert_eq!(
        i(
            started.first().context("start battle reply missing")?,
            "ret"
        ),
        0
    );
    let wrong = env.call(
        "CS_START_BATTLE",
        json!({"battle_uid":uid+1,"battle_type":kind,"battle_field_id":1000104,"battle_key":0}),
    )?;
    assert_ne!(
        i(wrong.first().context("start battle reply missing")?, "ret"),
        0
    );
    Ok(())
}
#[test]
fn progress_event_trigger_and_memoir_list_are_acknowledged() -> Result<()> {
    let mut env = TestGame::new()?;
    let trigger = env.call(
        "CS_PROGRESS_EVENT_TRIGGER",
        json!({"event":7,"args":["AQID"]}),
    )?;
    let reply = trigger.first().context("progress event reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    assert_eq!(i(reply, "event"), 7);
    assert_eq!(reply["args"], json!([[65, 81, 73, 68]]));

    let memoir = env.call("CS_REQ_AFFINITY_MEMOIR_EVENT_LIST", json!({}))?;
    let reply = memoir.first().context("memoir reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    assert!(rows(reply, "memoir_events").is_empty());
    Ok(())
}

#[test]
fn follow_channels_and_reward_tiers_are_recorded_once() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // A channel that is not in the authored table is refused.
    let invalid = env.reply(
        "CS_FOLLOW_REPORT_REQ",
        json!({"follow_ids": [999999i64]}),
        "SC_FOLLOW_REPORT_RSP",
    )?;
    assert_ne!(i(&invalid, "result"), 0, "an unknown channel is refused");
    let reported = env.reply(
        "CS_FOLLOW_REPORT_REQ",
        json!({"follow_ids": [101i64]}),
        "SC_FOLLOW_REPORT_RSP",
    )?;
    assert_eq!(i(&reported, "result"), 0);
    assert_eq!(numbers(&reported, "follow_ids"), vec![101]);
    // The reported channel is remembered and returned by the state query.
    let state = env.reply("CS_FOLLOW_REWARD_REQ", json!({}), "SC_FOLLOW_REWARD_RSP")?;
    assert_eq!(i(&state, "result"), 0);
    assert_eq!(numbers(&state, "followed_ids"), vec![101]);
    assert!(rows(&state, "reward_ids").is_empty());
    // The first tier needs one followed channel.
    let early = env.reply(
        "CS_FOLLOW_REWARD_CLAIM_REQ",
        json!({"reward_ids": [2i64]}),
        "SC_FOLLOW_REWARD_CLAIM_RSP",
    )?;
    assert_ne!(
        i(&early, "result"),
        0,
        "a tier above the follow count is refused"
    );
    let claimed = env.reply(
        "CS_FOLLOW_REWARD_CLAIM_REQ",
        json!({"reward_ids": [1i64]}),
        "SC_FOLLOW_REWARD_CLAIM_RSP",
    )?;
    assert_eq!(i(&claimed, "result"), 0);
    assert_eq!(numbers(&claimed, "reward_ids"), vec![1]);
    let receipt: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_reward_receipt WHERE role=?1 AND source='follow-reward:1' AND state='granted'",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(receipt, 1, "the tier reward is granted once");
    // A claimed tier cannot be claimed again.
    let repeated = env.reply(
        "CS_FOLLOW_REWARD_CLAIM_REQ",
        json!({"reward_ids": [1i64]}),
        "SC_FOLLOW_REWARD_CLAIM_RSP",
    )?;
    assert_ne!(i(&repeated, "result"), 0, "a claimed tier stays claimed");
    let state = env.reply("CS_FOLLOW_REWARD_REQ", json!({}), "SC_FOLLOW_REWARD_RSP")?;
    assert_eq!(numbers(&state, "reward_ids"), vec![1]);
    Ok(())
}

#[test]
fn collected_object_reports_its_affinity_event() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,1004,1)",
        params![role],
    )?;
    env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    // The placement 101 is a normal collectible, 103057 is a chest.
    for (uniq_id, event) in [(101i64, 3i64), (103057i64, 4i64)] {
        env.call(
            "CS_COLLECTION_OPERATE",
            json!({"uniq_id": uniq_id, "op": 1}),
        )?;
        // The team event counts for every owned affinity character.
        let reported: i64 = env.game.db()?.query_row(
            "SELECT COUNT(*) FROM qy_affinity_event_limit WHERE role=?1 AND event_type=?2 AND used>0",
            params![role, event],
            |r| r.get(0),
        )?;
        assert!(
            reported > 0,
            "the affinity event of the collectible is reported"
        );
    }
    Ok(())
}

#[test]
fn collection_collect_grants_authored_drop_and_persists_state() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // Object 101 (block 206001001001, template 20000) drops 770013 x15, which is
    // currency type 13, and auto-destroys on collection.
    let uniq_id = 101i64;
    let block = 206001001001i64;
    let listed = env.call("CS_COLLECTION_GET_LIST", json!({"block_list": [block]}))?;
    let list = listed.first().context("collection list reply missing")?;
    assert_eq!(i(list, "result"), 0);
    assert!(
        !rows(list, "item_list")
            .iter()
            .any(|r| i(r, "uniq_id") == uniq_id),
        "untouched default-state collectibles rely on the client's local table state"
    );

    let wallet_amount = |db: &Connection, kind: i64| -> Result<i64> {
        Ok(query(
            db,
            "SELECT amount FROM qy_wallet WHERE role=?1 AND type=?2",
            params![role, kind],
        )?
        .first()
        .map_or(0, |r| i(r, "amount")))
    };
    let before = wallet_amount(env.game.db()?, 13)?;
    let operated = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": uniq_id, "op": 1}),
    )?;
    let reply = operated
        .iter()
        .find(|r| r.get("collection_item").is_some())
        .context("collection operate reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    assert_eq!(i(&reply["collection_item"], "uniq_id"), uniq_id);
    assert_eq!(i(&reply["collection_item"], "status"), 3);
    assert_eq!(
        wallet_amount(env.game.db()?, 13)?,
        before + 15,
        "collect must grant the authored drop"
    );

    // Re-collecting is idempotent: no second grant, state already destroyed.
    let again = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": uniq_id, "op": 1}),
    )?;
    let again_reply = again
        .iter()
        .find(|r| r.get("collection_item").is_some())
        .context("collection operate reply missing")?;
    assert_eq!(i(again_reply, "result"), 0);
    assert_eq!(i(&again_reply["collection_item"], "status"), 3);
    assert_eq!(wallet_amount(env.game.db()?, 13)?, before + 15);
    let persisted_list = env.call("CS_COLLECTION_GET_LIST", json!({"block_list": [block]}))?;
    let persisted_items = rows(
        persisted_list
            .iter()
            .find(|r| r.get("item_list").is_some())
            .context("persisted collection list reply missing")?,
        "item_list",
    );
    assert!(
        persisted_items
            .iter()
            .any(|r| i(r, "uniq_id") == uniq_id && i(r, "status") == 3),
        "collected override must be returned by subsequent list syncs"
    );
    Ok(())
}

#[test]
fn functional_npc_positions_serve_map_and_id_queries_in_fixed_point() -> Result<()> {
    let mut env = TestGame::new()?;
    let object = env
        .game
        .content
        .row("npc", "p_functionalnpctable_main", 1101)
        .context("NPC 1101 missing")?;
    let map_id = i(object, "MapID");
    let id = i(object, "ID");
    assert_eq!(id, 1101);

    let by_id = env.reply(
        "CS_NPC_POS_BY_ID_REQ",
        json!({"npc_ids": [id, 999999999i64]}),
        "SC_NPC_POS_BY_ID_RES",
    )?;
    assert_eq!(i(&by_id, "result"), 0);
    let npcs = rows(&by_id, "npcs");
    assert_eq!(npcs.len(), 1);
    assert_eq!(i(&npcs[0], "id"), id);
    assert_eq!(i(&npcs[0]["pos"], "x"), -1842366);
    assert_eq!(i(&npcs[0]["pos"], "y"), 3688963);
    assert_eq!(i(&npcs[0]["pos"], "z"), 211703);
    assert_eq!(i(&npcs[0]["rot"], "x"), 0);
    assert_eq!(i(&npcs[0]["rot"], "y"), 4500);
    assert_eq!(i(&npcs[0]["rot"], "z"), 0);

    let expected_map_ids: HashSet<i64> = [
        "p_functionalnpctable_main",
        "p_functionalnpctable_qd",
        "p_functionalnpc_com",
        "p_functionalnpc_com_qd",
    ]
    .into_iter()
    .flat_map(|table| env.game.content.table("npc", table))
    .filter(|r| {
        i(r, "MapID") == map_id && r.get("Position").is_some() && r.get("Rotation").is_some()
    })
    .map(|r| i(r, "ID"))
    .collect();
    assert!(expected_map_ids.len() > 1);
    let by_map = env.reply(
        "CS_NPC_POS_REQ",
        json!({"map_ids": [map_id]}),
        "SC_NPC_POS_RES",
    )?;
    assert_eq!(i(&by_map, "result"), 0);
    let map_npcs = rows(&by_map, "npcs");
    assert_eq!(map_npcs.len(), expected_map_ids.len());
    assert!(
        map_npcs
            .iter()
            .all(|n| expected_map_ids.contains(&i(n, "id")))
    );

    // The cafe-ordering NormalConversationNPC lives in the Com composite table,
    // which carries no coordinates client-side and relies on this response.
    let cafe = env.reply(
        "CS_NPC_POS_BY_ID_REQ",
        json!({"npc_ids": [17010100i64]}),
        "SC_NPC_POS_BY_ID_RES",
    )?;
    assert_eq!(i(&cafe, "result"), 0);
    let cafe_npcs = rows(&cafe, "npcs");
    assert_eq!(cafe_npcs.len(), 1);
    assert_eq!(i(&cafe_npcs[0], "id"), 17010100);
    assert_eq!(i(&cafe_npcs[0]["pos"], "x"), 13_982_613);
    assert_eq!(i(&cafe_npcs[0]["pos"], "y"), 3_287_384);
    assert_eq!(i(&cafe_npcs[0]["pos"], "z"), 3_214_316);
    assert_eq!(i(&cafe_npcs[0]["rot"], "x"), 0);
    assert_eq!(i(&cafe_npcs[0]["rot"], "y"), 18_000);
    assert_eq!(i(&cafe_npcs[0]["rot"], "z"), 0);

    let too_many = env.reply(
        "CS_NPC_POS_BY_ID_REQ",
        json!({"npc_ids": vec![1i64; 201]}),
        "SC_NPC_POS_BY_ID_RES",
    )?;
    assert_ne!(i(&too_many, "result"), 0);
    assert!(rows(&too_many, "npcs").is_empty());

    let unknown = env.reply(
        "CS_NPC_POS_BY_ID_REQ",
        json!({"npc_ids": [999999999i64]}),
        "SC_NPC_POS_BY_ID_RES",
    )?;
    assert_eq!(i(&unknown, "result"), 0);
    assert!(rows(&unknown, "npcs").is_empty());
    Ok(())
}

#[test]
fn affinity_couple_action_records_the_completion_and_its_memoir_event() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,1004,1)",
        params![role],
    )?;
    let uid: i64 = env.game.db()?.query_row(
        "SELECT instance FROM qy_character WHERE role=?1 AND character=1004",
        params![role],
        |r| r.get(0),
    )?;
    env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    // The follow action is unlocked for every character at level one.
    let reply = env.reply(
        "CS_REQ_AFFINITY_COUPLE_ACTION",
        json!({"char_uid": uid, "couple_action_id": 100000}),
        "SC_RES_AFFINITY_COUPLE_ACTION",
    )?;
    assert_eq!(i(&reply, "result"), 0);
    assert_eq!(i(&reply, "char_uid"), uid);
    assert_eq!(i(&reply, "couple_action_id"), 100000);
    assert_eq!(
        i(&reply, "memoir_photo_id"),
        0,
        "the follow action has no authored photo"
    );
    let info = env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    let entry = rows(
        &info
            .iter()
            .find(|r| r.get("affinity_list").is_some())
            .context("affinity info reply missing")?
            .clone(),
        "affinity_list",
    )
    .iter()
    .find(|a| i(a, "char_uid") == uid)
    .cloned()
    .context("owned affinity entry missing")?;
    assert!(
        numbers(&entry["red_point_info"], "completed_couple_action_ids").contains(&100000),
        "the completed couple action is recorded"
    );
    let memoirs = env.reply(
        "CS_REQ_AFFINITY_MEMOIR_EVENT_LIST",
        json!({}),
        "SC_RES_AFFINITY_MEMOIR_EVENT_LIST",
    )?;
    let events = rows(&memoirs, "memoir_events");
    assert!(
        events
            .iter()
            .any(|e| i(e, "event_type") == 17 && i(e, "char_uid") == uid),
        "the couple action records its memoir event"
    );
    // A repeated couple action does not repeat the daily memoir record.
    let repeated = env.reply(
        "CS_REQ_AFFINITY_COUPLE_ACTION",
        json!({"char_uid": uid, "couple_action_id": 100000}),
        "SC_RES_AFFINITY_COUPLE_ACTION",
    )?;
    assert_eq!(i(&repeated, "result"), 0);
    let memoirs = env.reply(
        "CS_REQ_AFFINITY_MEMOIR_EVENT_LIST",
        json!({}),
        "SC_RES_AFFINITY_MEMOIR_EVENT_LIST",
    )?;
    assert_eq!(
        rows(&memoirs, "memoir_events")
            .iter()
            .filter(|e| i(e, "event_type") == 17)
            .count(),
        1,
        "the daily couple action record stays unique"
    );
    Ok(())
}

#[test]
fn affinity_date_task_is_accepted_and_completes_its_appointment_reward() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,1004,1)",
        params![role],
    )?;
    let uid: i64 = env.game.db()?.query_row(
        "SELECT instance FROM qy_character WHERE role=?1 AND character=1004",
        params![role],
        |r| r.get(0),
    )?;
    env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    // The appointment of the second date task is unlocked at affinity level 7.
    let row = query(
        env.game.db()?,
        "SELECT data FROM qy_affinity WHERE role=?1 AND uid=?2",
        params![role, uid],
    )?;
    let mut info = env
        .game
        .catalog()
        .decode("msg.AffinityInfo", &blob(&row[0]["data"])?)?;
    info["level"] = json!(7);
    info["exp"] = json!(0);
    let encoded = env.game.catalog().encode("msg.AffinityInfo", &info)?;
    env.game.db()?.execute(
        "UPDATE qy_affinity SET data=?1 WHERE role=?2 AND uid=?3",
        params![encoded, role, uid],
    )?;
    // The appointment requires the authored unlock task to be finished.
    let unlock_step: i64 = env
        .game
        .content
        .tasks
        .get(&(1, 91003))
        .map(|task| numbers(task, "steps")[0])
        .unwrap_or(0);
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,91003,?2,1,1)",
        params![role, unlock_step],
    )?;
    let accepted = env.reply(
        "CS_REQ_AFFINITY_ACCEPT_DATE_TASK",
        json!({"id": 100402}),
        "SC_RES_AFFINITY_ACCEPT_DATE_TASK",
    )?;
    assert_eq!(i(&accepted, "result"), 0);
    assert_eq!(i(&accepted, "id"), 100402);
    assert_eq!(i(&accepted, "date_task_id"), 111001);
    let started: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM offline_quest WHERE role=?1 AND type=1 AND task=111001 AND finished=0",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(started, 1, "the date task is started");
    // A locked appointment is refused.
    let locked = env.reply(
        "CS_REQ_AFFINITY_ACCEPT_DATE_TASK",
        json!({"id": 100403}),
        "SC_RES_AFFINITY_ACCEPT_DATE_TASK",
    )?;
    assert_ne!(
        i(&locked, "result"),
        0,
        "the level 10 appointment stays locked"
    );

    let before: i64 = env.game.db()?.query_row(
        "SELECT COALESCE(SUM(count),0) FROM offline_inventory WHERE role=?1 AND item=11201002",
        params![role],
        |r| r.get(0),
    )?;
    env.game.affinity_date_task_finished(1, 111001)?;
    let after: i64 = env.game.db()?.query_row(
        "SELECT COALESCE(SUM(count),0) FROM offline_inventory WHERE role=?1 AND item=11201002",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(after, before + 3, "the appointment reward is granted");
    let claimed: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_reward_receipt WHERE role=?1 AND source='affinity-date:100402' AND state='granted'",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(claimed, 1, "the appointment reward is recorded");
    // The completion is not granted twice.
    env.game.affinity_date_task_finished(1, 111001)?;
    let repeated: i64 = env.game.db()?.query_row(
        "SELECT COALESCE(SUM(count),0) FROM offline_inventory WHERE role=?1 AND item=11201002",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(repeated, after, "the appointment reward stays granted once");
    let info = env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    let entry = rows(
        &info
            .iter()
            .find(|r| r.get("affinity_list").is_some())
            .context("affinity info reply missing")?
            .clone(),
        "affinity_list",
    )
    .iter()
    .find(|a| i(a, "char_uid") == uid)
    .cloned()
    .context("owned affinity entry missing")?;
    assert!(
        numbers(&entry, "completed_date_task_ids").contains(&111001),
        "the finished date task is recorded"
    );
    Ok(())
}

#[test]
fn affinity_invite_spends_the_daily_invite_and_counts_the_place() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,1004,1)",
        params![role],
    )?;
    let uid: i64 = env.game.db()?.query_row(
        "SELECT instance FROM qy_character WHERE role=?1 AND character=1004",
        params![role],
        |r| r.get(0),
    )?;
    env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    let row = query(
        env.game.db()?,
        "SELECT data FROM qy_affinity WHERE role=?1 AND uid=?2",
        params![role, uid],
    )?;
    let mut info = env
        .game
        .catalog()
        .decode("msg.AffinityInfo", &blob(&row[0]["data"])?)?;
    info["level"] = json!(2);
    info["exp"] = json!(0);
    let encoded = env.game.catalog().encode("msg.AffinityInfo", &info)?;
    env.game.db()?.execute(
        "UPDATE qy_affinity SET data=?1 WHERE role=?2 AND uid=?3",
        params![encoded, role, uid],
    )?;
    let first = env.reply(
        "CS_REQ_AFFINITY_INVITE_START",
        json!({"char_uid": uid, "location_id": 12100002, "scenario_id": 883000}),
        "SC_RES_AFFINITY_INVITE_START",
    )?;
    assert_eq!(i(&first, "result"), 0);
    assert_eq!(i(&first, "invite_cnt"), 1);
    assert_eq!(i(&first, "daily_invite_remaining_cnt"), 1);
    let second = env.reply(
        "CS_REQ_AFFINITY_INVITE_START",
        json!({"char_uid": uid, "location_id": 12100002, "scenario_id": 883001}),
        "SC_RES_AFFINITY_INVITE_START",
    )?;
    assert_eq!(i(&second, "result"), 0);
    assert_eq!(i(&second, "invite_cnt"), 2);
    assert_eq!(i(&second, "daily_invite_remaining_cnt"), 0);
    let exhausted = env.reply(
        "CS_REQ_AFFINITY_INVITE_START",
        json!({"char_uid": uid, "location_id": 12100002, "scenario_id": 883000}),
        "SC_RES_AFFINITY_INVITE_START",
    )?;
    assert_eq!(
        i(&exhausted, "result"),
        i64::from(
            env.game
                .catalog()
                .code("ENM_TEXT_AFFINITY_INVITE_NOT_ENOUGH_CNT")?
        ),
        "the daily invite count is limited"
    );
    let foreign = env.reply(
        "CS_REQ_AFFINITY_INVITE_START",
        json!({"char_uid": uid, "location_id": 12100002, "scenario_id": 883014}),
        "SC_RES_AFFINITY_INVITE_START",
    )?;
    assert_ne!(i(&foreign, "result"), 0, "a foreign scenario is refused");
    let info = env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    let snapshot = info
        .iter()
        .find(|r| r.get("affinity_list").is_some())
        .context("affinity info reply missing")?;
    assert_eq!(i(snapshot, "daily_invite_remaining_cnt"), 0);
    let entry = rows(snapshot, "affinity_list")
        .iter()
        .find(|a| i(a, "char_uid") == uid)
        .cloned()
        .context("owned affinity entry missing")?;
    let places = rows(&entry, "invite_location_list");
    assert_eq!(places.len(), 1);
    assert_eq!(i(&places[0], "invite_cnt"), 2);
    assert_eq!(numbers(&places[0], "scenario_ids"), vec![883000, 883001]);
    Ok(())
}

#[test]
fn affinity_rollback_task_restores_the_date_task_and_is_rate_limited() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    let steps = numbers(
        env.game
            .content
            .tasks
            .get(&(1, 111001))
            .context("authored date task missing")?,
        "steps",
    );
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,111001,?2,1,0)",
        params![role, steps[1]],
    )?;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest_action VALUES(?1,1,111001,1110010100,1)",
        params![role],
    )?;
    let reply = env.reply(
        "CS_REQ_AFFINITY_ROLLBACK_TASK",
        json!({}),
        "SC_RES_AFFINITY_ROLLBACK_TASK",
    )?;
    assert_eq!(i(&reply, "result"), 0);
    let current: i64 = env.game.db()?.query_row(
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=111001",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(current, steps[0], "the date task returns to its first step");
    let cleared: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM offline_quest_action WHERE role=?1 AND type=1 AND task=111001",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(cleared, 0, "the rolled back task loses its progress");
    let repeated = env.reply(
        "CS_REQ_AFFINITY_ROLLBACK_TASK",
        json!({}),
        "SC_RES_AFFINITY_ROLLBACK_TASK",
    )?;
    assert_eq!(
        i(&repeated, "result"),
        i64::from(
            env.game
                .catalog()
                .code("ENM_TEXT_AFFINITY_ROLLBACK_TASK_TOO_FREQUENT")?
        ),
        "the rollback request is rate limited"
    );
    Ok(())
}

#[test]
fn affinity_memoir_events_photo_cover_and_assistant_persist() -> Result<()> {
    fn char_uid_for(game: &Game, role: i64, character: i64) -> Result<i64> {
        game.db()?.execute(
            "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,?2,1)",
            params![role, character],
        )?;
        Ok(game.db()?.query_row(
            "SELECT instance FROM qy_character WHERE role=?1 AND character=?2",
            params![role, character],
            |r| r.get(0),
        )?)
    }
    fn memoir_list(env: &mut TestGame) -> Result<Vec<Value>> {
        let reply = env.reply(
            "CS_REQ_AFFINITY_MEMOIR_EVENT_LIST",
            json!({}),
            "SC_RES_AFFINITY_MEMOIR_EVENT_LIST",
        )?;
        assert_eq!(i(&reply, "result"), 0);
        Ok(rows(&reply, "memoir_events").to_vec())
    }
    fn info_of(env: &mut TestGame, uid: i64) -> Result<Value> {
        let replies = env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
        let reply = replies
            .iter()
            .find(|r| r.get("affinity_list").is_some())
            .context("affinity info reply missing")?;
        assert_eq!(i(reply, "result"), 0);
        rows(reply, "affinity_list")
            .iter()
            .find(|a| i(a, "char_uid") == uid)
            .cloned()
            .context("owned affinity entry missing")
    }

    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    let uid = char_uid_for(&env.game, role, 1004)?;
    let uid2 = char_uid_for(&env.game, role, 1003)?;
    let uid3 = char_uid_for(&env.game, role, 1501)?;
    assert!(memoir_list(&mut env)?.is_empty());

    // SetAsAssistant (event_type 15) assigns position, records a memoir card and grants rule affinity.
    let assign = env.reply(
        "CS_REQ_AFFINITY_ASSISTANT",
        json!({"char_uid": uid, "assistant_pos": 1}),
        "SC_RES_AFFINITY_ASSISTANT",
    )?;
    assert_eq!(i(&assign, "result"), 0);
    assert!(
        rows(&assign, "affinity_list")
            .iter()
            .any(|a| i(a, "char_uid") == uid && i(a, "assistant_pos") == 1)
    );
    let list1 = memoir_list(&mut env)?;
    assert_eq!(list1.len(), 1);
    assert_eq!(i(&list1[0], "event_type"), 15);
    assert_eq!(i(&list1[0], "param"), 0);
    assert_eq!(i(&list1[0], "char_uid"), uid);
    assert_eq!(list1[0]["is_read"], json!(false));
    assert_eq!(list1[0]["is_favorite"], json!(false));
    let record_id = i(&list1[0], "id");

    // Assigning another character to the same slot displaces the first one.
    let second = env.reply(
        "CS_REQ_AFFINITY_ASSISTANT",
        json!({"char_uid": uid2, "assistant_pos": 1}),
        "SC_RES_AFFINITY_ASSISTANT",
    )?;
    assert_eq!(i(&second, "result"), 0);
    assert!(
        rows(&second, "affinity_list")
            .iter()
            .any(|a| i(a, "char_uid") == uid && i(a, "assistant_pos") == 0)
    );
    assert!(
        rows(&second, "affinity_list")
            .iter()
            .any(|a| i(a, "char_uid") == uid2 && i(a, "assistant_pos") == 1)
    );
    assert_eq!(i(&info_of(&mut env, uid)?, "assistant_pos"), 0);
    assert_eq!(i(&info_of(&mut env, uid2)?, "assistant_pos"), 1);

    // Invalid position rejected with native INVALID_ASSISTANT_POS code.
    let bad_pos = env.reply(
        "CS_REQ_AFFINITY_ASSISTANT",
        json!({"char_uid": uid, "assistant_pos": 99999}),
        "SC_RES_AFFINITY_ASSISTANT",
    )?;
    assert_eq!(
        i(&bad_pos, "result"),
        i64::from(
            env.game
                .catalog()
                .code("ENM_TEXT_AFFINITY_INVALID_ASSISTANT_POS")?
        )
    );

    // Read memoir events returns full read_ids for the character and is idempotent.
    let read = env.reply(
        "CS_REQ_AFFINITY_READ_MEMOIR_EVENT",
        json!({"char_uid": uid, "ids": [record_id]}),
        "SC_RES_AFFINITY_READ_MEMOIR_EVENT",
    )?;
    assert_eq!(i(&read, "result"), 0);
    assert_eq!(numbers(&read, "read_ids"), vec![record_id]);
    let reread = env.reply(
        "CS_REQ_AFFINITY_READ_MEMOIR_EVENT",
        json!({"char_uid": uid, "ids": [record_id]}),
        "SC_RES_AFFINITY_READ_MEMOIR_EVENT",
    )?;
    assert_eq!(i(&reread, "result"), 0);
    assert_eq!(numbers(&reread, "read_ids"), vec![record_id]);

    let bad_read = env.reply(
        "CS_REQ_AFFINITY_READ_MEMOIR_EVENT",
        json!({"char_uid": uid, "ids": [record_id + 999]}),
        "SC_RES_AFFINITY_READ_MEMOIR_EVENT",
    )?;
    assert_ne!(i(&bad_read, "result"), 0);

    let fav = env.reply(
        "CS_REQ_AFFINITY_MEMOIR_FAVORITE",
        json!({"char_uid": uid, "id": record_id, "is_favorite": true}),
        "SC_RES_AFFINITY_MEMOIR_FAVORITE",
    )?;
    assert_eq!(i(&fav, "result"), 0);
    assert_eq!(fav["is_favorite"], json!(true));
    let after_fav = memoir_list(&mut env)?;
    assert!(after_fav.iter().any(|e| i(e, "id") == record_id
        && e["is_favorite"] == json!(true)
        && e["is_read"] == json!(true)));

    let fav_missing = env.reply(
        "CS_REQ_AFFINITY_MEMOIR_FAVORITE",
        json!({"char_uid": uid, "id": record_id + 999, "is_favorite": false}),
        "SC_RES_AFFINITY_MEMOIR_FAVORITE",
    )?;
    assert_ne!(i(&fav_missing, "result"), 0);

    // Re-triggering plain-title param=0 event 15 deduplicates the memoir card.
    env.reply(
        "CS_REQ_AFFINITY_ASSISTANT",
        json!({"char_uid": uid, "assistant_pos": 2}),
        "SC_RES_AFFINITY_ASSISTANT",
    )?;
    assert_eq!(
        memoir_list(&mut env)?
            .iter()
            .filter(|e| i(e, "event_type") == 15 && i(e, "char_uid") == uid)
            .count(),
        1
    );

    // Parameterized stage-up (21) accepts authored stage 2, rejects unknown param 99.
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 21, "char_uid": uid, "count": 1, "param": 2}),
    )?;
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 21, "char_uid": uid, "count": 1, "param": 2}),
    )?;
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 21, "char_uid": uid, "count": 1, "param": 99}),
    )?;
    let after_stage = memoir_list(&mut env)?;
    assert_eq!(
        after_stage
            .iter()
            .filter(|e| i(e, "event_type") == 21 && i(e, "param") == 2)
            .count(),
        1
    );
    assert!(
        !after_stage
            .iter()
            .any(|e| i(e, "event_type") == 21 && i(e, "param") == 99)
    );

    // CompanionMilestone (23) only records RecordArgs params (100/300/500), not 50.
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 23, "char_uid": uid, "count": 1, "param": 50}),
    )?;
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 23, "char_uid": uid, "count": 1, "param": 100}),
    )?;
    assert!(
        memoir_list(&mut env)?
            .iter()
            .any(|e| i(e, "event_type") == 23 && i(e, "param") == 100)
    );
    assert!(
        !memoir_list(&mut env)?
            .iter()
            .any(|e| i(e, "event_type") == 23 && i(e, "param") == 50)
    );

    // Souvenir (25) defaults param to RecordArgs 100403, records memoir and unlocks photo 100403.
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 25, "char_uid": uid, "count": 1, "param": 0}),
    )?;
    assert!(
        memoir_list(&mut env)?
            .iter()
            .any(|e| i(e, "event_type") == 25 && i(e, "param") == 100403)
    );
    let info1 = info_of(&mut env, uid)?;
    assert_eq!(i(&info1, "assistant_pos"), 2);
    assert!(numbers(&info1, "unlocked_memoir_photos").contains(&100403));

    // Photo read requires unlocked photos; cover photo accepts unlocked and 0.
    let pr_ok = env.reply(
        "CS_REQ_AFFINITY_READ_MEMOIR_PHOTO",
        json!({"char_uid": uid, "memoir_photo_ids": [100403]}),
        "SC_RES_AFFINITY_READ_MEMOIR_PHOTO",
    )?;
    assert_eq!(i(&pr_ok, "result"), 0);
    assert_eq!(numbers(&pr_ok, "read_memoir_photos"), vec![100403]);
    let pr_locked = env.reply(
        "CS_REQ_AFFINITY_READ_MEMOIR_PHOTO",
        json!({"char_uid": uid, "memoir_photo_ids": [100401]}),
        "SC_RES_AFFINITY_READ_MEMOIR_PHOTO",
    )?;
    assert_ne!(i(&pr_locked, "result"), 0);

    let cov = env.reply(
        "CS_REQ_AFFINITY_SET_COVER_PHOTO",
        json!({"char_uid": uid, "memoir_photo_id": 100403}),
        "SC_RES_AFFINITY_SET_COVER_PHOTO",
    )?;
    assert_eq!(i(&cov, "result"), 0);
    assert_eq!(i(&info_of(&mut env, uid)?, "cover_photo_id"), 100403);
    let cov_clear = env.reply(
        "CS_REQ_AFFINITY_SET_COVER_PHOTO",
        json!({"char_uid": uid, "memoir_photo_id": 0}),
        "SC_RES_AFFINITY_SET_COVER_PHOTO",
    )?;
    assert_eq!(i(&cov_clear, "result"), 0);
    assert_eq!(i(&info_of(&mut env, uid)?, "cover_photo_id"), 0);

    // Event rule rate limits: Event 5 (Chat, IsRecord=0, daily limited) caps repeated reports.
    let chat_rule = env
        .game
        .content
        .table("affinity", "p_affinityevent")
        .iter()
        .find(|r| i(r, "Event") == 5)
        .cloned()
        .context("Event 5 rule missing")?;
    assert!(!flag(&chat_rule, "IsRecord"));
    let limit_value = i(&chat_rule, "LimitValue");
    assert!(limit_value > 0);
    let first_event = env.reply(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 5, "char_uid": uid3, "count": 100, "param": 0}),
        "SC_RES_AFFINITY_EVENT",
    )?;
    assert_eq!(i(&first_event, "result"), 0);
    let after_first = info_of(&mut env, uid3)?;
    assert!(i(&after_first, "exp") > 0 || i(&after_first, "level") > 1);
    env.reply(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 5, "char_uid": uid3, "count": 100, "param": 0}),
        "SC_RES_AFFINITY_EVENT",
    )?;
    let after_second = info_of(&mut env, uid3)?;
    assert_eq!(after_second["level"], after_first["level"]);
    assert_eq!(after_second["exp"], after_first["exp"]);

    // IntArgs filter: Event 19 only accepts dungeon params 202015/202025.
    let before_int = info_of(&mut env, uid3)?;
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 19, "char_uid": uid3, "count": 1, "param": 999}),
    )?;
    let after_bad_int = info_of(&mut env, uid3)?;
    assert_eq!(before_int["level"], after_bad_int["level"]);
    assert_eq!(before_int["exp"], after_bad_int["exp"]);
    let ok_int = env.reply(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 19, "char_uid": uid3, "count": 1, "param": 202015}),
        "SC_RES_AFFINITY_EVENT",
    )?;
    assert_eq!(i(&ok_int, "result"), 0);
    let after_good_int = info_of(&mut env, uid3)?;
    assert!(
        i(&after_good_int, "exp") > i(&after_bad_int, "exp")
            || i(&after_good_int, "level") > i(&after_bad_int, "level")
    );

    // Team event (Target=2) with char_uid=0 applies across owned affinity characters without error.
    let team_reply = env.reply(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 19, "char_uid": 0, "count": 1, "param": 202015}),
        "SC_RES_AFFINITY_EVENT",
    )?;
    assert_eq!(i(&team_reply, "result"), 0);
    Ok(())
}

#[test]
fn world_context_action_completes_when_the_player_reaches_the_authored_world() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // The authored step waits for world 234 while the story runs in the city.
    let step = 21120018i64;
    let action = 2112001800i64;
    let task = 21120i64;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,?2,?3,1,0)",
        params![role, task, step],
    )?;
    // The city world does not satisfy the authored world context.
    env.game.quest_pump()?;
    let pending: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM offline_quest_action WHERE role=?1 AND type=1 AND task=?2 AND action=?3 AND progress>=1",
        params![role, task, action],
        |r| r.get(0),
    )?;
    assert_eq!(pending, 0, "the world context does not match yet");
    let current: i64 = env.game.db()?.query_row(
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
        params![role, task],
        |r| r.get(0),
    )?;
    assert_eq!(current, step, "the step waits for its world");

    // Entering the authored world completes the action and advances the step.
    env.game.map = 234001001001;
    env.game.quest_pump()?;
    let done: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM offline_quest_action WHERE role=?1 AND type=1 AND task=?2 AND action=?3 AND progress>=1",
        params![role, task, action],
        |r| r.get(0),
    )?;
    assert_eq!(done, 1, "the world context action completes");
    let current: i64 = env.game.db()?.query_row(
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
        params![role, task],
        |r| r.get(0),
    )?;
    assert_eq!(current, 21120030, "the quest advances past the world wait");
    Ok(())
}

#[test]
fn world_context_failure_condition_rolls_the_step_back_to_its_authored_step() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    // Task 91001 runs in the mind palace; its step fails when the player is
    // back in the main city and returns to the first arrival step.
    let task = 91001i64;
    let step = 91001008i64;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,?2,?3,1,0)",
        params![role, task, step],
    )?;
    // Progress of an earlier step is discarded by the rollback.
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest_action VALUES(?1,1,?2,9100100200,1)",
        params![role, task],
    )?;
    env.game.quest_pump()?;
    let current: i64 = env.game.db()?.query_row(
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
        params![role, task],
        |r| r.get(0),
    )?;
    assert_eq!(
        current, 91001001,
        "the failed step returns to its rollback step"
    );
    let cleared: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM offline_quest_action WHERE role=?1 AND type=1 AND task=?2 AND action=9100100200",
        params![role, task],
        |r| r.get(0),
    )?;
    assert_eq!(cleared, 0, "the rolled back range loses its progress");
    Ok(())
}

#[test]
fn client_reported_failure_condition_rolls_the_step_back_to_its_authored_step() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // The battle-failure condition of task 31017 is reported by the client.
    let task = 31017i64;
    let step = 31017035i64;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,?2,?3,1,0)",
        params![role, task, step],
    )?;
    let replies = env.call(
        "CS_TASK_ACTION_UPDATE",
        json!({"task_type": 1, "action_id": 3101703550i64, "progress": 1}),
    )?;
    assert!(
        replies
            .iter()
            .any(|r| i(r, "result") == 0 && r.get("result").is_some()),
        "the reported failure is accepted"
    );
    let current: i64 = env.game.db()?.query_row(
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
        params![role, task],
        |r| r.get(0),
    )?;
    assert_eq!(
        current, 31017031,
        "the failed step returns to its rollback step"
    );
    Ok(())
}

#[test]
fn container_collect_scatters_its_children_instead_of_being_consumed_for_nothing() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    let uniq_id = 100005i64;
    let block = 100001002003i64;
    // The authored container template of this placement.
    let drop_id = {
        let object = env
            .game
            .content
            .table("collection", "p_worldcollectobjtable")
            .iter()
            .find(|o| i(o, "ID") == uniq_id)
            .context("no authored container placement")?;
        let template = env
            .game
            .content
            .row("collection", "p_collectiontable", i(object, "TemplateID"))
            .context("no authored container template")?;
        i(template, "CollectionDropID")
    };
    let groups: Vec<i64> = env
        .game
        .content
        .table("collection", "p_collectiondroptable")
        .iter()
        .filter(|r| i(r, "CollectionDropID") == drop_id)
        .map(|r| i(r, "GroupID"))
        .collect();
    let groups: std::collections::BTreeSet<i64> = groups.into_iter().collect();

    let operated = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": uniq_id, "op": 1}),
    )?;
    let reply = operated
        .iter()
        .find(|r| r.get("collection_item").is_some())
        .context("collection operate reply missing")?;
    assert_eq!(
        i(reply, "result"),
        0,
        "an authored container is collectable"
    );
    assert_eq!(i(&reply["collection_item"], "status"), 3);

    // One child per authored drop group is scattered around the container.
    let ntf = operated
        .iter()
        .find(|r| r.get("ntf_list").is_some())
        .context("collection scatter notification missing")?;
    let children = rows(ntf, "ntf_list");
    assert_eq!(
        children.len(),
        groups.len(),
        "every authored drop group contributes one scattered child"
    );
    let mut ids = std::collections::BTreeSet::new();
    for child in children {
        assert!(i(child, "uniq_id") >= 1_000_000_000);
        assert!(
            ids.insert(i(child, "uniq_id")),
            "child identities are unique"
        );
    }

    // The container is consumed and the children persist for the next session.
    let stored: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_collection WHERE role=?1 AND uniq_id=?2 AND status=3",
        params![role, uniq_id],
        |r| r.get(0),
    )?;
    assert_eq!(stored, 1, "the container is persisted as consumed");
    let dynamic: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_collection_dynamic WHERE role=?1",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(dynamic, children.len() as i64);

    let relisted = env.call("CS_COLLECTION_GET_LIST", json!({"block_list": [block]}))?;
    let list2 = relisted.first().context("collection list reply missing")?;
    for child in children {
        assert!(
            rows(list2, "item_list")
                .iter()
                .any(|r| i(r, "uniq_id") == i(child, "uniq_id")),
            "a scattered child must be restored by the list sync"
        );
    }
    Ok(())
}

#[test]
fn city_wide_collection_list_only_sends_overrides_in_compact_envelopes() -> Result<()> {
    let mut env = TestGame::new()?;
    let mut world100_blocks: Vec<i64> = env
        .game
        .content
        .table("catalog", "p_mapdatatable")
        .iter()
        .filter(|r| i(r, "WorldID") == 100)
        .map(|r| i(r, "ID"))
        .collect();
    world100_blocks.sort_unstable();
    world100_blocks.dedup();
    assert!(world100_blocks.contains(&100001001001));

    let request = env.game.catalog().reply(
        "CS_COLLECTION_GET_LIST",
        &json!({"block_list": world100_blocks, "skip_dynamic": false}),
    )?;
    let replies = env.game.process(request, 123456789, 31214)?;
    let expected_id = env.game.catalog().ids["SC_COLLECTION_GET_LIST"];
    let reply = replies
        .iter()
        .find(|e| e.command().ok() == Some(expected_id))
        .context("SC_COLLECTION_GET_LIST reply missing")?;
    let decoded = env
        .game
        .catalog()
        .decode(env.game.catalog().command_type(expected_id)?, &reply.body)?;
    assert_eq!(i(&decoded, "result"), 0);
    assert!(
        rows(&decoded, "item_list").is_empty(),
        "a fresh profile has no persisted collection overrides"
    );
    assert!(
        reply.encode()?.len() < 1024,
        "city-wide initial collection sync must stay small enough for client OnRecvMsg"
    );

    // Persist one override in a world-100 block and verify only that item returns.
    let object = env
        .game
        .content
        .table("collection", "p_worldcollectobjtable")
        .iter()
        .find(|o| i(o, "BlockID") == 100001001001)
        .context("no authored collectible in main city block")?;
    let uniq_id = i(object, "ID");
    env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": uniq_id, "op": 1}),
    )?;
    let request = env.game.catalog().reply(
        "CS_COLLECTION_GET_LIST",
        &json!({"block_list": [100001001001i64]}),
    )?;
    let replies = env.game.process(request, 123456789, 31214)?;
    let reply = replies
        .iter()
        .find(|e| e.command().ok() == Some(expected_id))
        .context("SC_COLLECTION_GET_LIST reply missing")?;
    let decoded = env
        .game
        .catalog()
        .decode(env.game.catalog().command_type(expected_id)?, &reply.body)?;
    let items = rows(&decoded, "item_list");
    assert!(items.iter().any(|item| i(item, "uniq_id") == uniq_id));
    assert!(
        reply.encode()?.len() < 4096,
        "override-only collection sync stays compact even in a populated city block"
    );
    Ok(())
}

#[test]
fn container_scatter_spawns_children_that_grant_the_authored_reward() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // A container template carries CollectionDropID instead of a DropID; the
    // authored p_collectiondroptable resolves it to child templates.
    let (container_template, drop_id) = {
        let container = env
            .game
            .content
            .table("collection", "p_collectiontable")
            .iter()
            .find(|r| i(r, "CollectionDropID") > 0 && flag(r, "AutoDestroy"))
            .context("no authored container template")?;
        (i(container, "ID"), i(container, "CollectionDropID"))
    };
    let authored: Vec<i64> = env
        .game
        .content
        .table("collection", "p_collectiondroptable")
        .iter()
        .filter(|r| i(r, "CollectionDropID") == drop_id)
        .map(|r| i(r, "CollectionID"))
        .collect();
    assert!(!authored.is_empty(), "container drop group is empty");
    // The container object placed in the world for this template.
    let (uniq_id, block_id) = {
        let object = env
            .game
            .content
            .table("collection", "p_worldcollectobjtable")
            .iter()
            .find(|o| i(o, "TemplateID") == container_template)
            .context("no authored container placement")?;
        (i(object, "ID"), i(object, "BlockID"))
    };

    let wallet = |db: &Connection, kind: i64| -> Result<i64> {
        Ok(query(
            db,
            "SELECT amount FROM qy_wallet WHERE role=?1 AND type=?2",
            params![role, kind],
        )?
        .first()
        .map_or(0, |r| i(r, "amount")))
    };
    let before = wallet(env.game.db()?, 13)?;

    let operated = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": uniq_id, "op": 1}),
    )?;
    let reply = operated
        .iter()
        .find(|r| r.get("collection_item").is_some())
        .context("collection operate reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    assert_eq!(i(&reply["collection_item"], "status"), 3);

    // The scattered children are announced through SC_COLLECTION_DATA_NTF.
    let ntf = operated
        .iter()
        .find(|r| r.get("ntf_list").is_some())
        .context("collection scatter notification missing")?;
    let children = rows(ntf, "ntf_list");
    assert_eq!(
        children.len(),
        authored.len(),
        "every authored drop group contributes one scattered child"
    );
    for child in children {
        assert!(
            authored.contains(&i(child, "cfg_id")),
            "scattered child must come from the authored drop table"
        );
        assert!(i(child, "uniq_id") >= 1_000_000_000);
        assert_eq!(i(child, "from_type"), 2, "children come from a collectible");
        assert_eq!(i(child, "from_id"), uniq_id);
        assert_eq!(i(child, "status"), 1);
    }

    // Collecting a scattered child grants its own authored drop.
    let (child_id, expected) = {
        let reward = children
            .iter()
            .find(|c| {
                env.game
                    .content
                    .row("collection", "p_collectiontable", i(c, "cfg_id"))
                    .is_some_and(|t| !numbers(t, "DropID").is_empty())
            })
            .context("no scattered child carries a reward")?;
        let child_id = i(reward, "uniq_id");
        let expected: i64 = env
            .game
            .content
            .row("collection", "p_collectiontable", i(reward, "cfg_id"))
            .map(|t| {
                numbers(t, "DropID")
                    .into_iter()
                    .filter_map(|d| env.game.fixed_drop(d).ok())
                    .flatten()
                    .filter(|(item, _)| env.game.content.currency(*item) == Some(13))
                    .map(|(_, count)| count)
                    .sum()
            })
            .unwrap_or(0);
        (child_id, expected)
    };
    let child_operated = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": child_id, "op": 1}),
    )?;
    let child_reply = child_operated
        .iter()
        .find(|r| r.get("collection_item").is_some())
        .context("child collection reply missing")?;
    assert_eq!(i(child_reply, "result"), 0);
    assert_eq!(
        wallet(env.game.db()?, 13)?,
        before + expected,
        "collecting the scattered child must grant its authored drop"
    );

    // The scattered child survives a reconnect and is returned by the list sync.
    let relisted = env.call("CS_COLLECTION_GET_LIST", json!({"block_list": [block_id]}))?;
    let list = relisted.first().context("collection list reply missing")?;
    assert!(
        rows(list, "item_list")
            .iter()
            .any(|r| i(r, "uniq_id") == child_id),
        "a scattered child must be restored by the list sync"
    );
    Ok(())
}

#[test]
fn locked_collectible_unlocks_when_its_authored_condition_is_met() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // LockPicking is the only unlock type the client implements; the locked
    // object references a P_LockInstanceTable identity.
    let (uniq_id, lock) = {
        let locked = env
            .game
            .content
            .table("collection", "p_worldcollectobjtable")
            .iter()
            .find(|o| i(o, "CollectUnlockType") == 3 && !numbers(o, "UnlockParam").is_empty())
            .context("no authored lock-picking collectible")?;
        (i(locked, "ID"), numbers(locked, "UnlockParam")[0])
    };
    assert_eq!(
        env.game.collection_status(uniq_id)?,
        0,
        "a locked collectible reports ECS_LOCK"
    );

    let opened = env.call(
        "CS_LOCK_PICKING_ACTION_REQ",
        json!({"lock_instance_id": lock, "durability_consume": 0, "is_success": true}),
    )?;
    let reply = opened
        .iter()
        .find(|r| r.get("result").is_some())
        .context("lock picking reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    assert!(flag(reply, "is_success"), "a solved lock reports success");
    assert_eq!(
        env.game.collection_status(uniq_id)?,
        1,
        "a successful lock pick releases the collectible"
    );
    let stored: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_collection WHERE role=?1 AND uniq_id=?2 AND status=1",
        params![role, uniq_id],
        |r| r.get(0),
    )?;
    assert_eq!(stored, 1, "the unlock must persist");
    Ok(())
}

#[test]
fn activity_list_res_encodes_task_submessages_required_by_client_lua() -> Result<()> {
    let mut env = TestGame::new()?;
    let request = env
        .game
        .catalog()
        .reply("CS_ACTIVITY_LIST_REQ", &json!({}))?;
    let replies = env.game.process(request, 123456789, 31214)?;
    let expected_id = env.game.catalog().ids["SC_ACTIVITY_LIST_RES"];
    let reply = replies
        .iter()
        .find(|e| e.command().ok() == Some(expected_id))
        .context("SC_ACTIVITY_LIST_RES reply missing")?;
    let decoded = env
        .game
        .catalog()
        .decode(env.game.catalog().command_type(expected_id)?, &reply.body)?;
    assert_eq!(i(&decoded, "result"), 0);
    let infos = decoded["activity_list"]["activity_infos"]
        .as_array()
        .context("activity_infos array missing")?;
    assert!(!infos.is_empty(), "offered activities must be listed");
    for info in infos {
        for field in ["recommend_task", "early_required_task"] {
            assert!(
                info[field].is_object(),
                "ActivityInfo {field} must be present on the wire so Lua pb.decode yields a table, not nil"
            );
        }
    }
    Ok(())
}
#[test]
fn buff_item_use_applies_authored_outside_buffs() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT INTO offline_inventory VALUES(?1,?2,1) ON CONFLICT(role,item) DO UPDATE SET count=excluded.count",
        params![role, 21206001],
    )?;
    let character: i64 = env.game.db()?.query_row(
        "SELECT instance FROM qy_character WHERE role=?1 ORDER BY instance LIMIT 1",
        [role],
        |r| r.get(0),
    )?;
    let replies = env.call(
        "CS_ITEM_USE_COUNT",
        json!({"item_id":21206001,"item_num":1,"params":[character]}),
    )?;
    let used = replies
        .iter()
        .find(|r| r.get("total").is_some())
        .context("item use reply missing")?;
    assert_eq!(i(used, "result"), 0, "buff item use must succeed");
    let added = replies
        .iter()
        .find(|r| r.get("data").is_some())
        .context("buff add reply missing")?;
    assert_eq!(i(&added["data"], "id"), 140001);
    assert_eq!(i(&added["data"], "left_time"), -1);
    assert_eq!(i(&added["data"], "left_battle"), 1);
    let stored = query(
        env.game.db()?,
        "SELECT buff FROM qy_buff WHERE role=?1",
        [role],
    )?;
    assert_eq!(stored.len(), 1);
    assert_eq!(i(&stored[0], "buff"), 140001);
    let bag = query(
        env.game.db()?,
        "SELECT count FROM offline_inventory WHERE role=?1 AND item=21206001",
        [role],
    )?;
    assert_eq!(i(&bag[0], "count"), 0, "used buff item must be consumed");
    let sync = env.call("CS_BUFF_SYNC", json!({}))?;
    let data = rows(sync.first().context("buff sync reply missing")?, "data");
    assert_eq!(data.len(), 1);
    assert_eq!(i(&data[0], "id"), 140001);
    Ok(())
}
#[test]
fn buff_item_rejects_unauthored_effect_and_replaces_mutex_group() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT INTO offline_inventory VALUES(?1,?2,1) ON CONFLICT(role,item) DO UPDATE SET count=excluded.count",
        params![role, 21206031],
    )?;
    let rejected = env.call(
        "CS_ITEM_USE_COUNT",
        json!({"item_id":21206031,"item_num":1}),
    )?;
    let used = rejected
        .iter()
        .find(|r| r.get("total").is_some())
        .context("item use reply missing")?;
    assert_ne!(i(used, "result"), 0, "unauthored buff effect must fail");
    let empty = query(
        env.game.db()?,
        "SELECT buff FROM qy_buff WHERE role=?1",
        [role],
    )?;
    assert!(empty.is_empty(), "rejected item must not apply a buff");
    let bag = query(
        env.game.db()?,
        "SELECT count FROM offline_inventory WHERE role=?1 AND item=21206031",
        [role],
    )?;
    assert_eq!(i(&bag[0], "count"), 1, "rejected item must stay in the bag");
    for item in [21207001, 21206046] {
        env.game.db()?.execute(
            "INSERT INTO offline_inventory VALUES(?1,?2,1) ON CONFLICT(role,item) DO UPDATE SET count=excluded.count",
            params![role, item],
        )?;
        env.call("CS_ITEM_USE_COUNT", json!({"item_id":item,"item_num":1}))?;
    }
    let stored = query(
        env.game.db()?,
        "SELECT buff FROM qy_buff WHERE role=?1 ORDER BY buff",
        [role],
    )?;
    let ids = stored.iter().map(|r| i(r, "buff")).collect::<Vec<_>>();
    assert_eq!(ids, vec![120013, 150011], "mutex group buff must replace");
    Ok(())
}
#[test]
fn authored_world_sources_switch_temporary_teams_with_computed_attributes() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.quest_begin(1, 11002)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=11002024,activated=1 WHERE role=?1 AND type=1 AND task=11002",
        [role],
    )?;
    let kind = env
        .game
        .content
        .enum_value("EnmTmpTeamType", "ENM_TMP_TEAM_TYPE_WORLD")?;
    let reply = env.reply(
        "CS_SET_TMP_TEAM_REQ",
        json!({"team_type":kind,"team_src":{"src":1100216u64,"src_ext":1}}),
        "SC_SET_TMP_TEAM_RSP",
    )?;
    assert_eq!(reply["result"], 0, "story source 1100216 must be accepted");
    let members = reply["cur_team"]["team_data"]["member_data"]
        .as_array()
        .context("member list missing")?
        .clone();
    assert_eq!(members.len(), 2, "team 16 carries two characters");
    assert_eq!(members[0]["character_id"], 1002);
    assert_eq!(members[1]["character_id"], 1006);
    let ids = members.iter().map(|m| i(m, "inst_id")).collect::<Vec<_>>();
    let attributes = env.reply(
        "CS_OUTSIDE_ATTRIB_QUERY",
        json!({"inst_id":ids}),
        "SC_OUTSIDE_ATTRIB_QUERY",
    )?;
    assert_eq!(attributes["result"], 0);
    let data = attributes["data"]
        .as_array()
        .context("attribute rows missing")?;
    assert_eq!(data.len(), 2);
    for row in data {
        let list = row["attrib_data"]
            .as_array()
            .context("attrib_data missing")?;
        assert!(!list.is_empty(), "a temporary character carries attributes");
        assert!(
            list.iter()
                .any(|a| i(a, "attrib_type") == 101 && i(a, "total_base") > 0),
            "the computed profile carries the maximum health attribute"
        );
    }
    Ok(())
}

#[test]
fn dungeon_entry_finish_records_victory_rewards_and_satisfies_type_28() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,31100,31100007,1,0)",
        [role],
    )?;

    let full = env.reply("CS_DUNGEONS_FULL_DATA", json!({}), "SC_DUNGEONS_FULL_DATA")?;
    assert_eq!(i(&full, "result"), 0);
    let groups = rows(&full["data"]["group_state_data"], "list");
    assert!(
        groups
            .iter()
            .any(|g| i(g, "dungeons_group_id") == 20700 && i(g, "state") == 2),
        "the hidden world-level boss group is open"
    );

    let not_first = env.reply(
        "CS_DUNGEONS_SWEEP_REQ",
        json!({"dungeons_id":207004u64,"count":1}),
        "SC_DUNGEONS_SWEEP_RSP",
    )?;
    assert_eq!(
        i(&not_first, "result"),
        i64::from(
            env.game
                .catalog()
                .code("ENM_TEXT_DUNGEONS_SWEEP_NOT_FIRST_PASS")?
        )
    );

    let entered = env.reply(
        "CS_DUNGEONS_ENTER",
        json!({"dungeons_id":207004u64,"reward_select_drop_id":606001,"continuous_times":1}),
        "SC_DUNGEONS_ENTER",
    )?;
    assert_eq!(i(&entered, "result"), 0);
    assert_eq!(i(&entered, "continuous_times"), 1);
    let mat_before = query(
        env.game.db()?,
        "SELECT count FROM offline_inventory WHERE role=?1 AND item=11201003",
        [role],
    )?;

    let finished = env.reply(
        "CS_DUNGEONS_FINISH",
        json!({"dungeons_id":207004u64,"victory":true}),
        "SC_DUNGEONS_FINISH",
    )?;
    assert_eq!(i(&finished, "result"), 0);
    assert!(!rows(&finished, "reward_list").is_empty());
    let counts = query(
        env.game.db()?,
        "SELECT count FROM qy_dungeon_finish WHERE role=?1 AND dungeon=207004",
        [role],
    )?;
    assert_eq!(i(&counts[0], "count"), 1);
    let active = query(
        env.game.db()?,
        "SELECT * FROM qy_dungeon_active WHERE role=?1",
        [role],
    )?;
    assert!(active.is_empty());
    let step = query(
        env.game.db()?,
        "SELECT finished FROM offline_quest WHERE role=?1 AND type=1 AND task=31100",
        [role],
    )?;
    assert_eq!(
        i(&step[0], "finished"),
        1,
        "the type-28 wait advances and finishes the last authored step"
    );
    let mat_after = query(
        env.game.db()?,
        "SELECT count FROM offline_inventory WHERE role=?1 AND item=11201003",
        [role],
    )?;
    assert!(i(&mat_after[0], "count") > i(&mat_before[0], "count"));

    let swept = env.reply(
        "CS_DUNGEONS_SWEEP_REQ",
        json!({"dungeons_id":207004u64,"count":1}),
        "SC_DUNGEONS_SWEEP_RSP",
    )?;
    assert_eq!(i(&swept, "result"), 0);
    assert!(!rows(&swept, "reward_list").is_empty());
    let counts = query(
        env.game.db()?,
        "SELECT count FROM qy_dungeon_finish WHERE role=?1 AND dungeon=207004",
        [role],
    )?;
    assert_eq!(i(&counts[0], "count"), 2);

    let repeated = env.reply(
        "CS_DUNGEONS_ENTER",
        json!({"dungeons_id":207004u64,"reward_select_drop_id":606001,"continuous_times":1}),
        "SC_DUNGEONS_ENTER",
    )?;
    assert_eq!(i(&repeated, "result"), 0);
    let finished = env.reply(
        "CS_DUNGEONS_FINISH",
        json!({"dungeons_id":207004u64,"victory":true}),
        "SC_DUNGEONS_FINISH",
    )?;
    assert_eq!(i(&finished, "result"), 0);
    let stray = env.reply(
        "CS_DUNGEONS_FINISH",
        json!({"dungeons_id":207004u64,"victory":true}),
        "SC_DUNGEONS_FINISH",
    )?;
    assert_eq!(
        i(&stray, "result"),
        i64::from(env.game.catalog().code("ENM_TEXT_DUNGEONS_NOT_IN")?)
    );

    // A vitality-cost dungeon needs stamina; the authored cost is charged on entry.
    let no_stamina = env.reply(
        "CS_DUNGEONS_ENTER",
        json!({"dungeons_id":201011u64,"reward_select_drop_id":332101,"continuous_times":1}),
        "SC_DUNGEONS_ENTER",
    )?;
    assert_eq!(
        i(&no_stamina, "result"),
        i64::from(env.game.catalog().code("ENM_TEXT_STAMINA_NOT_ENOUGH")?)
    );
    env.game.db()?.execute(
        "INSERT INTO qy_energy(role,stamina,anchor) VALUES(?1,30,?2) ON CONFLICT(role) DO UPDATE SET stamina=30,anchor=excluded.anchor",
        params![role, crate::now() as i64],
    )?;
    let paid = env.reply(
        "CS_DUNGEONS_ENTER",
        json!({"dungeons_id":201011u64,"reward_select_drop_id":332101,"continuous_times":1}),
        "SC_DUNGEONS_ENTER",
    )?;
    assert_eq!(i(&paid, "result"), 0, "stamina is enough after seeding");
    let stamina: i64 =
        env.game
            .db()?
            .query_row("SELECT stamina FROM qy_energy WHERE role=?1", [role], |r| {
                r.get(0)
            })?;
    assert_eq!(stamina, 0, "VitalityCost 30 was deducted");
    let paid_finish = env.reply(
        "CS_DUNGEONS_FINISH",
        json!({"dungeons_id":201011u64,"victory":true}),
        "SC_DUNGEONS_FINISH",
    )?;
    assert_eq!(i(&paid_finish, "result"), 0);
    Ok(())
}

#[test]
fn wanted_poster_entry_records_hotel_and_satisfies_type_33() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,41006,41006001,1,0)",
        [role],
    )?;

    let outside = env.reply(
        "CS_WANTED_OUTSIDE_DATA",
        json!({"group_id":1}),
        "SC_WANTED_OUTSIDE_DATA",
    )?;
    assert_eq!(i(&outside, "result"), 0);
    let types = rows(&outside, "wanted_types");
    assert_eq!(types.len(), 3);
    assert!(
        types
            .iter()
            .all(|t| !rows(t, "wanted_list").is_empty() && i(t, "type_id") >= 101)
    );

    let entered = env.reply(
        "CS_ENTER_WANTED",
        json!({"id":10101,"character_ids":[]}),
        "SC_ENTER_WANTED",
    )?;
    assert_eq!(i(&entered, "result"), 0);
    let state = query(
        env.game.db()?,
        "SELECT entry,poster,map FROM qy_wanted_state WHERE role=?1",
        [role],
    )?;
    assert_eq!(i(&state[0], "entry"), 10101);
    assert_eq!(i(&state[0], "poster"), 101);
    assert_eq!(i(&state[0], "map"), 232001001001);
    let progress = query(
        env.game.db()?,
        "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=1 AND task=41006 AND action=4100600100",
        [role],
    )?;
    assert_eq!(i(&progress[0], "progress"), 1);
    let step = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=41006",
        [role],
    )?;
    assert_ne!(i(&step[0], "step"), 41006001);

    let inside = env.reply("CS_WANTED_INSIDE_DATA", json!({}), "SC_WANTED_INSIDE_DATA")?;
    assert_eq!(i(&inside, "result"), 0);
    assert_eq!(i(&inside, "wanted_id"), 10101);

    let target = json!({"role_id":role,"map_id":232001001001u64});
    let enter_map = env.reply("CS_ENTER_MAP", target.clone(), "SC_ENTER_MAP")?;
    assert_eq!(
        i(&enter_map, "result"),
        0,
        "an entered poster map is admitted"
    );
    let finish_map = env.reply("CS_FIN_ENTER_MAP", target, "SC_FIN_ENTER_MAP")?;
    assert_eq!(i(&finish_map, "result"), 0);
    let back = json!({"role_id":role,"map_id":100001001001u64});
    let return_map = env.reply("CS_ENTER_MAP", back.clone(), "SC_ENTER_MAP")?;
    assert_eq!(
        i(&return_map, "result"),
        0,
        "leaving the hotel map is allowed"
    );
    env.reply("CS_FIN_ENTER_MAP", back, "SC_FIN_ENTER_MAP")?;

    let left = env.reply(
        "CS_WANTED_LEAVE",
        json!({"wanted_id":10101}),
        "SC_WANTED_LEAVE",
    )?;
    assert_eq!(i(&left, "result"), 0);
    let state = query(
        env.game.db()?,
        "SELECT * FROM qy_wanted_state WHERE role=?1",
        [role],
    )?;
    assert!(state.is_empty());
    Ok(())
}

#[test]
fn abyss_challenge_finish_stars_rewards_and_satisfies_type_43() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,41008,41008002,1,0)",
        [role],
    )?;

    let info = env.reply("CS_REQ_ABYSS_INFO", json!({}), "SC_RES_ABYSS_INFO")?;
    assert_eq!(i(&info, "result"), 0);
    let abysses = rows(&info["abyss_data"], "abyss_list");
    assert_eq!(abysses.len(), 3);
    let layers = rows(&abysses[0], "layer_list");
    assert!(!layers.is_empty());
    assert!(
        rows(&abysses[0], "layer_list")
            .iter()
            .all(|l| i(l, "star") == 0)
    );

    let locked = env.reply(
        "CS_REQ_ABYSS_ENTER",
        json!({"abyss_id":1000,"layer":2,"room":1}),
        "SC_RES_ABYSS_ENTER",
    )?;
    assert_eq!(
        i(&locked, "result"),
        i64::from(
            env.game
                .catalog()
                .code("ENM_TEXT_ABYSS_LAYER_NOT_UNLOCKED")?
        )
    );
    let entered = env.reply(
        "CS_REQ_ABYSS_ENTER",
        json!({"abyss_id":1000,"layer":1,"room":1}),
        "SC_RES_ABYSS_ENTER",
    )?;
    assert_eq!(i(&entered, "result"), 0);

    let abyss_map = json!({"role_id":role,"map_id":203001001001u64});
    let enter_map = env.reply("CS_ENTER_MAP", abyss_map.clone(), "SC_ENTER_MAP")?;
    assert_eq!(
        i(&enter_map, "result"),
        0,
        "an active abyss map is admitted"
    );
    env.reply("CS_FIN_ENTER_MAP", abyss_map, "SC_FIN_ENTER_MAP")?;

    let progress = env.reply(
        "CS_REQ_ABYSS_PROGRESS_UPDATE",
        json!({"abyss_id":1000,"layer":1,"room":1,"finish_time":50000u64}),
        "SC_RES_ABYSS_PROGRESS_UPDATE",
    )?;
    assert_eq!(i(&progress, "result"), 0);
    assert!(i(&progress, "play_id") > 0);

    let finished = env.reply(
        "CS_REQ_ABYSS_FINISH",
        json!({"abyss_id":1000,"task_finish":[100101,100102,100103],"finish_reason":0,"is_win":true}),
        "SC_RES_ABYSS_FINISH",
    )?;
    assert_eq!(i(&finished, "result"), 0);
    assert_eq!(
        i(&finished, "cur_star"),
        3,
        "50s clears all three authored thresholds"
    );
    assert_eq!(i(&finished, "layer_star"), 3);
    assert_eq!(i(&finished, "abyss_star"), 3);
    let clears = query(
        env.game.db()?,
        "SELECT star,passed FROM qy_abyss_clear WHERE role=?1 AND abyss=1000 AND layer=1",
        [role],
    )?;
    assert_eq!(i(&clears[0], "star"), 3);
    assert_eq!(i(&clears[0], "passed"), 1);
    assert!(
        query(
            env.game.db()?,
            "SELECT * FROM qy_abyss_active WHERE role=?1",
            [role]
        )?
        .is_empty()
    );
    let progress = query(
        env.game.db()?,
        "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=1 AND task=41008 AND action=4100800200",
        [role],
    )?;
    assert_eq!(i(&progress[0], "progress"), 1);
    let step = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=41008",
        [role],
    )?;
    assert_eq!(i(&step[0], "step"), 41008003);

    let coins_before = query(
        env.game.db()?,
        "SELECT amount FROM qy_wallet WHERE role=?1 AND type=1",
        [role],
    )?;
    let claimed = env.reply(
        "CS_REQ_ABYSS_STAR_AWARD",
        json!({"abyss_id":1000}),
        "SC_RES_ABYSS_STAR_AWARD",
    )?;
    assert_eq!(i(&claimed, "result"), 0);
    assert_eq!(i(&claimed, "star_count"), 3);
    assert!(!rows(&claimed, "award_list").is_empty());
    let coins_after = query(
        env.game.db()?,
        "SELECT amount FROM qy_wallet WHERE role=?1 AND type=1",
        [role],
    )?;
    assert!(i(&coins_after[0], "amount") > i(&coins_before[0], "amount"));
    let again = env.reply(
        "CS_REQ_ABYSS_STAR_AWARD",
        json!({"abyss_id":1000}),
        "SC_RES_ABYSS_STAR_AWARD",
    )?;
    assert_eq!(
        i(&again, "result"),
        i64::from(env.game.catalog().code("ENM_TEXT_ABYSS_STAR_AWARD_ALL")?)
    );

    let back = json!({"role_id":role,"map_id":100001001001u64});
    let return_map = env.reply("CS_ENTER_MAP", back.clone(), "SC_ENTER_MAP")?;
    assert_eq!(
        i(&return_map, "result"),
        0,
        "leaving the abyss map is allowed"
    );
    env.reply("CS_FIN_ENTER_MAP", back, "SC_FIN_ENTER_MAP")?;
    let progress = query(
        env.game.db()?,
        "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=1 AND task=41008 AND action=4100800300",
        [role],
    )?;
    assert_eq!(i(&progress[0], "progress"), 1);
    let step = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=41008",
        [role],
    )?;
    assert_eq!(i(&step[0], "step"), 41008005);
    Ok(())
}

#[test]
fn worn_refined_and_enchanted_equipment_folds_authored_modifiers_into_attributes() -> Result<()> {
    let mut env = TestGame::new()?;
    env.game
        .admin_command("/epiphany 72500030 refine 3 enchant 1 2 enchant 2 4")?;
    env.game.admin_command("/implement 71201011 refine 2")?;
    let roster = env.game.characters()?;
    let starter = roster.first().context("starter character missing")?;
    let character = i(starter, "inst_id");
    let char_id = i(starter, "character_id");
    env.game
        .admin_command(&format!("/charset {char_id} level 30"))?;

    let enchant_only = env.game.equipment_modifier_rows(&[json!({
        "tid": 72805175,
        "refine_level_array": [0,0,0,0,0],
        "enchant_data": {"slots": [{"id":1,"level":2},{"id":2,"level":4},{"id":0,"level":0},{"id":0,"level":0}]}
    })])?;
    let find = |rows: &[Value], kind: i64| {
        rows.iter()
            .find(|r| i(r, "attrib_type") == kind)
            .cloned()
            .unwrap_or(Value::Null)
    };
    assert_eq!(i(&find(&enchant_only, 101), "total_add"), 5_340_000);
    assert_eq!(i(&find(&enchant_only, 102), "total_add"), 850_000);

    let refine_only = env.game.equipment_modifier_rows(&[json!({
        "tid": 71201011,
        "refine_level_array": [2],
        "enchant_data": {"slots": []}
    })])?;
    assert_eq!(i(&find(&refine_only, 102), "total_add"), 192_000);

    let instances = env.game.instances(true)?;
    let epiphany = instances
        .iter()
        .find(|e| i(e, "tid") == 72500030)
        .context("granted epiphany missing")?;
    let implement = instances
        .iter()
        .find(|e| i(e, "tid") == 71201011)
        .context("granted implement missing")?;
    for e in [epiphany, implement] {
        let reply = env.reply(
            "CS_EQUIPMENT_WEAR",
            json!({"owner_uid": character, "uid": i(e, "uid")}),
            "SC_EQUIPMENT_WEAR",
        )?;
        assert_eq!(
            reply["result"], 0,
            "refined/enchanted gear must be wearable"
        );
    }
    let attributes = env.reply(
        "CS_OUTSIDE_ATTRIB_QUERY",
        json!({"inst_id": [character]}),
        "SC_OUTSIDE_ATTRIB_QUERY",
    )?;
    assert_eq!(attributes["result"], 0);
    let list = attributes["data"][0]["attrib_data"]
        .as_array()
        .context("attrib_data missing")?;
    let row = |kind: i64| {
        list.iter()
            .find(|r| i(r, "attrib_type") == kind)
            .cloned()
            .unwrap_or(Value::Null)
    };
    assert!(i(&row(101), "total_add") >= 5_340_000);
    assert!(i(&row(102), "total_add") >= 1_042_000);
    Ok(())
}

#[test]
fn wanted_hotel_meta_credit_talent_shop_settlement_and_lock_picking() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    env.game.admin_command("/give 31000003 60")?;
    let talent = env.reply("CS_WANTED_TALENT_REQ", json!({}), "SC_WANTED_TALENT_RSP")?;
    assert_eq!(i(&talent, "result"), 0);
    let trees = rows(&talent, "talent_list");
    assert_eq!(trees.len(), 1);
    assert_eq!(i(&trees[0], "points"), 60);
    let activated = env.reply(
        "CS_WANTED_TALENT_ACTIVE_REQ",
        json!({"node_id": 1101}),
        "SC_WANTED_TALENT_ACTIVE_RSP",
    )?;
    assert_eq!(i(&activated, "result"), 0);
    let locked = env.reply(
        "CS_WANTED_TALENT_ACTIVE_REQ",
        json!({"node_id": 1102}),
        "SC_WANTED_TALENT_ACTIVE_RSP",
    )?;
    assert_ne!(i(&locked, "result"), 0);
    let reset = env.reply(
        "CS_WANTED_TALENT_RESET_REQ",
        json!({"talent_id": 1}),
        "SC_WANTED_TALENT_RESET_RSP",
    )?;
    assert_eq!(i(&reset, "result"), 0);
    assert_eq!(i(&reset["talent"], "points"), 60);
    assert_eq!(i(&reset["talent"], "points_used"), 0);

    env.game.admin_command("/give 31000004 600")?;
    let credit = env.reply("CS_WANTED_CREDIT_DATA", json!({}), "SC_WANTED_CREDIT_DATA")?;
    assert_eq!(i(&credit, "result"), 0);
    assert_eq!(i(&credit, "weekly_credit"), 600);
    assert_eq!(i(&credit, "credit_max_week"), 3000);
    assert_eq!(i(&credit, "credit_group_id"), 1);
    let claim = env.reply(
        "CS_WANTED_CREDIT_CLAIM",
        json!({"award_id": 101}),
        "SC_WANTED_CREDIT_CLAIM",
    )?;
    assert_eq!(i(&claim, "result"), 0);
    let duplicate = env.reply(
        "CS_WANTED_CREDIT_CLAIM",
        json!({"award_id": 101}),
        "SC_WANTED_CREDIT_CLAIM",
    )?;
    assert_ne!(i(&duplicate, "result"), 0);
    let unreached = env.reply(
        "CS_WANTED_CREDIT_CLAIM",
        json!({"award_id": 102}),
        "SC_WANTED_CREDIT_CLAIM",
    )?;
    assert_ne!(i(&unreached, "result"), 0);
    let claimed: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_wanted_credit_claim WHERE role=?1 AND award=101",
        [role],
        |r| r.get(0),
    )?;
    assert_eq!(claimed, 1);

    let switch = env.reply(
        "CS_WANTED_WP_SWITCH_SET_REQ",
        json!({"id": 1, "value": 1}),
        "SC_WANTED_WP_SWITCH_SET_RSP",
    )?;
    assert_eq!(i(&switch, "result"), 0);
    assert_eq!(i(&switch, "value"), 1);
    let switches = env.reply(
        "CS_WANTED_WP_SWITCH_QUERY_REQ",
        json!({}),
        "SC_WANTED_WP_SWITCH_QUERY_RSP",
    )?;
    assert_eq!(rows(&switches, "switches").len(), 3);
    let drop = env.reply(
        "CS_WANTED_CHOOSE_DROP_SET_REQ",
        json!({"entry_id": 10101, "indexes": [2, 0]}),
        "SC_WANTED_CHOOSE_DROP_SET_RSP",
    )?;
    assert_eq!(i(&drop, "result"), 0);
    let queried = env.reply(
        "CS_WANTED_CHOOSE_DROP_QUERY_REQ",
        json!({"entry_id": 10101}),
        "SC_WANTED_CHOOSE_DROP_QUERY_RSP",
    )?;
    assert_eq!(queried["choose_drops"][0]["indexes"], json!([0, 2]));

    let entered = env.reply(
        "CS_ENTER_WANTED",
        json!({"id": 10101, "character_ids": []}),
        "SC_ENTER_WANTED",
    )?;
    assert_eq!(i(&entered, "result"), 0);
    let inside = env.reply("CS_WANTED_INSIDE_DATA", json!({}), "SC_WANTED_INSIDE_DATA")?;
    assert_eq!(i(&inside, "result"), 0);
    assert!(i(&inside["step_data"], "event_id") > 0);
    assert!(!rows(&inside, "npc_list").is_empty());
    assert_eq!(i(&inside, "max_step"), 8);
    let shop = env.reply(
        "CS_WANTED_SHOP_REQ",
        json!({"shop_id": 101, "wanted_id": 10101}),
        "SC_WANTED_SHOP_RES",
    )?;
    assert_eq!(i(&shop, "result"), 0);
    assert_eq!(rows(&shop["shop"], "goods_list").len(), 3);
    let adventure = env.reply(
        "CS_WANTED_ADVENTURE_CHANGE_REQ",
        json!({"adventure_id": 100, "content_id": 10001, "dialog_id": 1010101, "wanted_id": 10101}),
        "SC_WANTED_ADVENTURE_CHANGE_RES",
    )?;
    assert_eq!(i(&adventure, "result"), 0);

    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 64, "hotel route did not settle");
        let inside = env.reply("CS_WANTED_INSIDE_DATA", json!({}), "SC_WANTED_INSIDE_DATA")?;
        assert_eq!(i(&inside, "result"), 0);
        let step = inside["step_data"].clone();
        let event_id = i(&step, "event_id");
        let event = env
            .game
            .content
            .row("wanted", "p_wantedpostereventtable", event_id)
            .context("wanted event missing")?
            .clone();
        let door = i(&event, "DoorNpcId");
        let npcs = rows(&inside, "npc_list").to_vec();
        let max_step = i(&inside, "max_step");
        if i(&step, "status") == 0 {
            let target = npcs
                .iter()
                .find(|n| i(n, "id") != door)
                .map(|n| i(n, "id"))
                .unwrap_or(door);
            let reply = env.reply(
                "CS_WANTED_NPC_INTERACT_REQ",
                json!({"npc_id": target}),
                "SC_WANTED_NPC_INTERACT_RSP",
            )?;
            assert_eq!(i(&reply, "result"), 0);
            continue;
        }
        if i(&step, "step") < max_step {
            let reply = env.reply(
                "CS_WANTED_NPC_INTERACT_REQ",
                json!({"npc_id": door}),
                "SC_WANTED_NPC_INTERACT_RSP",
            )?;
            assert_eq!(i(&reply, "result"), 0);
            continue;
        }
        break;
    }
    let credit_before = i(
        &env.reply("CS_WANTED_CREDIT_DATA", json!({}), "SC_WANTED_CREDIT_DATA")?,
        "weekly_credit",
    );
    assert!(credit_before > 600, "step clears must add weekly credit");
    let talent_before = env.reply("CS_WANTED_TALENT_REQ", json!({}), "SC_WANTED_TALENT_RSP")?;
    assert!(
        i(&rows(&talent_before, "talent_list")[0], "points") > 0,
        "step clears must add talent points"
    );

    let over = env.reply(
        "CS_WANTED_OVER",
        json!({"wanted_id": 10101}),
        "SC_WANTED_OVER",
    )?;
    assert_eq!(i(&over, "result"), 0);
    assert!(flag(&over, "victory"));
    assert_eq!(i(&over, "finish_count"), 1);
    assert!(!rows(&over, "award_first").is_empty());
    let count: i64 = env.game.db()?.query_row(
        "SELECT count FROM qy_wanted_entry WHERE role=?1 AND entry=10101",
        [role],
        |r| r.get(0),
    )?;
    assert_eq!(count, 1);
    let left = env.reply(
        "CS_WANTED_LEAVE",
        json!({"wanted_id": 10101}),
        "SC_WANTED_LEAVE",
    )?;
    assert_eq!(i(&left, "result"), 0);

    let info = env.reply(
        "CS_LOCK_PICKING_DATA_REQ",
        json!({}),
        "SC_LOCK_PICKING_DATA_RSP",
    )?;
    assert_eq!(i(&info, "result"), 0);
    assert_eq!(i(&info["info"]["pin_info"], "quality"), 1);
    assert_eq!(i(&info["info"]["pin_info"], "count"), 5);
    assert_eq!(i(&info["info"]["pin_info"], "durability"), 100);
    assert_eq!(i(&info["info"]["pin_info"], "max_count"), 5);
    assert_eq!(i(&info["info"]["pin_info"], "max_durability"), 100);
    Ok(())
}

#[test]
fn gacha_unlock_pushes_live_and_tutorial_draw_completes_11002() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest WHERE role=?1 AND type=1 AND task=11002", [role])?;
    env.game.db()?.execute("DELETE FROM offline_quest_action WHERE role=?1 AND type=1 AND task=11002", [role])?;
    env.game.db()?.execute("DELETE FROM qy_unlock WHERE role=?1 AND kind='feature' AND id=17", [role])?;
    env.game.quest_begin(1, 11002)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=11002054,activated=1,finished=0 WHERE role=?1 AND type=1 AND task=11002",
        [role],
    )?;
    let before = env.reply("CS_UNLOCK_DATA_GET", json!({}), "SC_UNLOCK_DATA_GET")?;
    assert!(
        !rows(&before, "unlock_feature_list")
            .iter()
            .any(|f| i(f, "feature_id") == 17)
    );
    let unlock_ntf = env.reply(
        "CS_TASK_ACTION_UPDATE",
        json!({"task_type": 1, "action_id": 1100205400, "progress": 1}),
        "SC_UNLOCK_FEATURE_UPDATE_NTF",
    )?;
    assert!(
        rows(&unlock_ntf, "unlock_feature_list")
            .iter()
            .any(|f| i(f, "feature_id") == 17)
    );
    env.reply(
        "CS_TASK_ACTION_UPDATE",
        json!({"task_type": 1, "action_id": 1100205900, "progress": 1}),
        "SC_TASK_ACTION_UPDATE",
    )?;
    assert_eq!(env.game.owned(21100001)?, 1);
    assert_eq!(
        env.game.quest(1, 11002)?.unwrap().0["current_step"]["step_id"],
        11002061
    );
    let gacha = env.reply(
        "CS_Do_Gacha_Req",
        json!({"pool_id": 1001, "is_mult": false}),
        "SC_Gacha_Result",
    )?;
    assert_eq!(gacha["result"], 0);
    assert_eq!(env.game.owned(21100001)?, 0);
    assert_eq!(env.game.owned(11041004)?, 1);
    assert!(env.game.quest(1, 11002)?.unwrap().1);
    Ok(())
}

#[test]
fn team_level_command_world_level_unlock_and_persistence_protocols_work() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // 1) /level 16 sets exact team level while keeping world level 1 and unlocks quest 99988.
    env.game.quest_begin(1, 99988)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=9998801,activated=1,finished=0 WHERE role=?1 AND type=1 AND task=99988",
        [role],
    )?;
    env.game.admin_command("/level 16")?;
    let lv = env.game.level()?;
    assert_eq!(i(&lv, "team_level"), 16);
    assert_eq!(i(&lv, "world_level_max"), 1);
    env.game.quest_pump()?;
    assert!(env.game.quest(1, 99988)?.unwrap().1);

    // 2) Map target tracking persistence
    let track = env.reply(
        "CS_MAP_TRACK_TARGET",
        json!({"map_id": 100001001001u64, "tag_id": 9001u64, "tag_type": 2u32}),
        "SC_MAP_TRACK_TARGET",
    )?;
    assert_eq!(track["result"], 0);
    let all_targets = env.reply("CS_MAP_GET_ALL_TARGETS", json!({}), "SC_MAP_GET_ALL_TARGETS")?;
    assert_eq!(rows(&all_targets, "tracked_target_list").len(), 1);
    assert_eq!(i(&rows(&all_targets, "tracked_target_list")[0], "tag_id"), 9001);
    let cancel = env.reply(
        "CS_MAP_CANCEL_TRACK_TARGET",
        json!({"map_id": 100001001001u64, "tag_id": 9001u64, "tag_type": 2u32}),
        "SC_MAP_CANCEL_TRACK_TARGET",
    )?;
    assert_eq!(cancel["result"], 0);
    let empty_targets = env.reply("CS_MAP_GET_ALL_TARGETS", json!({}), "SC_MAP_GET_ALL_TARGETS")?;
    assert!(rows(&empty_targets, "tracked_target_list").is_empty());

    // 3) InteractState update / query / delete
    let upd = env.reply(
        "CS_INTERACTSTATE_UPDATE_REQ",
        json!({"interact_state": {"type": 1, "inst_id": 17010100, "state": 2}}),
        "SC_INTERACTSTATE_UPDATE_RSP",
    )?;
    assert_eq!(upd["result"], 0);
    let states = env.reply("CS_INTERACTSTATE_ALL_DATA_REQ", json!({}), "SC_INTERACTSTATE_ALL_DATA_RSP")?;
    assert_eq!(rows(&states, "interact_states").len(), 1);
    env.reply(
        "CS_INTERACTSTATE_DEL_REQ",
        json!({"type": 1, "inst_id": 17010100}),
        "SC_INTERACTSTATE_DEL_RSP",
    )?;
    let states_after = env.reply("CS_INTERACTSTATE_ALL_DATA_REQ", json!({}), "SC_INTERACTSTATE_ALL_DATA_RSP")?;
    assert!(rows(&states_after, "interact_states").is_empty());

    // 4) NPC interact records, guide book, favorite gameplay, urban memory track, redpoints, blackboard
    let trig = env.reply(
        "CS_NPC_INTERACT_RECORD_TRIGGER",
        json!({"record": {"npc_id": 17010100u64, "interact_state": 2}}),
        "SC_NPC_INTERACT_RECORD_TRIGGER",
    )?;
    assert_eq!(trig["result"], 0);
    let recs = env.reply("CS_NPC_INTERACT_RECORD_GET_DATA", json!({}), "SC_NPC_INTERACT_RECORD_GET_DATA")?;
    assert_eq!(rows(&recs, "records").len(), 1);

    let guide_set = env.reply(
        "CS_CHANGE_GUIDING_CHARACTER_REQ",
        json!({"character_id": 1001}),
        "SC_CHANGE_GUIDING_CHARACTER_RSP",
    )?;
    assert_eq!(guide_set["result"], 0);
    let mat_set = env.reply(
        "CS_CHANGE_MATERIAL_SWITCH_REQ",
        json!({"material_switch_state": true}),
        "SC_CHANGE_MATERIAL_SWITCH_RSP",
    )?;
    assert_eq!(mat_set["result"], 0);
    let guide_get = env.reply("CS_CHARACTER_GUIDE_BOOK_REQ", json!({}), "SC_CHARACTER_GUIDE_BOOK_RSP")?;
    assert_eq!(i(&guide_get, "character_id"), 1001);
    assert_eq!(guide_get["material_switch_state"], true);

    env.reply(
        "CS_FAVORITE_GAMEPLAY_CHANGE_REQ",
        json!({"entry_id": 207004, "is_add": true}),
        "SC_FAVORITE_GAMEPLAY_CHANGE_RSP",
    )?;
    let favs = env.reply("CS_FAVORITE_GAMEPLAY_FULL_REQ", json!({}), "SC_FAVORITE_GAMEPLAY_FULL_RSP")?;
    assert_eq!(numbers(&favs, "favorite_ids"), vec![207004]);

    env.reply(
        "CS_URBAN_MEMORY_SET_TRACK_REQ",
        json!({"tracked_core_collection_id": 555u64}),
        "SC_URBAN_MEMORY_SET_TRACK_RSP",
    )?;
    let um = env.reply("CS_URBAN_MEMORY_GET_TRACK_REQ", json!({}), "SC_URBAN_MEMORY_GET_TRACK_RSP")?;
    assert_eq!(i(&um, "tracked_core_collection_id"), 555);

    let rp_mark = env.reply(
        "CS_REQ_REDPOINT_MARKREAD",
        json!({"mark_static_read_list": [101], "mark_dynamic_read_list": [{"red_point_id": 202, "bussiness_ids": [999u64]}]}),
        "SC_RES_REDPOINT_MARKREAD",
    )?;
    assert_eq!(rp_mark["result"], 0);
    let rp_list = env.reply("CS_REQ_REDPOINT_LIST", json!({}), "SC_RES_REDPOINT_LIST")?;
    assert_eq!(numbers(&rp_list, "static_red_point_list"), vec![101]);
    assert_eq!(rows(&rp_list, "dynamic_red_point_list").len(), 1);

    let bb_upd = env.reply(
        "CS_BLACKBOARD_UPDATE_REQ",
        json!({"group_id": 1, "chars": [{"char_uid": 1u64, "entries": [{"key": b"hp_ratio", "value": 0.75}]}]}),
        "SC_BLACKBOARD_UPDATE_RSP",
    )?;
    assert_eq!(bb_upd["result"], 0);
    let bb_qry = env.reply("CS_BLACKBOARD_QUERY_REQ", json!({"group_id": 1}), "SC_BLACKBOARD_QUERY_RSP")?;
    assert_eq!(rows(&bb_qry, "chars").len(), 1);

    // 5) Profile showcase characters, role rename, friend lists, and item decomposition
    let inst = i(&env.game.characters()?[0], "inst_id");
    let disp_set = env.reply(
        "CS_PROFILE_CHANGE_DISPLAY_CHARACTERS_REQ",
        json!({"display_character_id_list": [inst]}),
        "SC_PROFILE_CHANGE_DISPLAY_CHARACTERS_RSP",
    )?;
    assert_eq!(disp_set["result"], 0);
    assert_eq!(rows(&disp_set, "display_character_list").len(), 1);
    let disp_qry = env.reply(
        "CS_PROFILE_QUERY_DISPLAY_CHARACTERS_REQ",
        json!({"uid": role, "display_character_id_list": [inst]}),
        "SC_PROFILE_QUERY_DISPLAY_CHARACTERS_RSP",
    )?;
    assert_eq!(disp_qry["result"], 0);
    assert_eq!(rows(&disp_qry, "query_result_list").len(), 1);

    let renamed = env.reply(
        "CS_RENAME_ROLE",
        json!({"new_name": "Aimi".as_bytes()}),
        "SC_RENAME_ROLE",
    )?;
    assert_eq!(renamed["result"], 0);
    let full_profile = env.reply("CS_PROFILE_FULL_DATA_REQ", json!({}), "SC_PROFILE_FULL_DATA_RSP")?;
    assert_eq!(blob(&full_profile["profile_data"]["name"])?, b"Aimi");

    for (req, rsp) in [
        ("CS_FRIEND_RECEIVED_APPLY_LIST_REQ", "SC_FRIEND_RECEIVED_APPLY_LIST_RSP"),
        ("CS_FRIEND_SENT_APPLY_LIST_REQ", "SC_FRIEND_SENT_APPLY_LIST_RSP"),
        ("CS_FRIEND_RECOMMEND_LIST_REQ", "SC_FRIEND_RECOMMEND_LIST_RSP"),
        ("CS_FRIEND_BLACKLIST_REQ", "SC_FRIEND_BLACKLIST_RSP"),
    ] {
        let r = env.reply(req, json!({}), rsp)?;
        assert_eq!(r["result"], 0);
    }

    env.game.admin_command("/give 41030001 5")?;
    let before_41030004 = env.game.stack(41030004)?;
    let decomp = env.reply(
        "CS_DECOMPOSE_ITEM",
        json!({"items": [{"item_id": 41030001, "count": 2}]}),
        "SC_DECOMPOSE_ITEM",
    )?;
    assert_eq!(decomp["result"], 0);
    assert_eq!(env.game.stack(41030001)?, 3);
    assert_eq!(env.game.stack(41030004)?, before_41030004 + 40);
    Ok(())
}

#[test]
fn time_only_outside_buff_survives_sync_and_battle_until_clock_expiry() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // Buff 1 is authored with DurationTime=300, DurationBattle=-1 (time-only, unlimited battles).
    let mut changes = Vec::new();
    env.game.apply_buffs(&[1], &mut changes)?;
    let synced = env.reply("CS_BUFF_SYNC", json!({}), "SC_BUFF_SYNC")?;
    assert_eq!(i(&synced, "result"), 0);
    let data = rows(&synced, "data");
    assert!(
        data.iter()
            .any(|b| i(b, "id") == 1 && i(b, "left_battle") == -1 && i(b, "left_time") > 0),
        "time-only buff must remain active on login sync"
    );

    // Winning a battle must not decrement or delete a time-only buff (`left_battle == -1`).
    let mut battle_out = Vec::new();
    env.game.consume_battle_buffs(&mut battle_out)?;
    assert!(
        battle_out.is_empty(),
        "time-only buff with remaining time must not expire after a battle"
    );
    let after_battle = env.reply("CS_BUFF_SYNC", json!({}), "SC_BUFF_SYNC")?;
    assert!(
        rows(&after_battle, "data")
            .iter()
            .any(|b| i(b, "id") == 1 && i(b, "left_battle") == -1),
        "time-only buff must persist after battle completion"
    );

    // Once wall-clock time elapses past DurationTime, sync deletes the expired buff.
    env.game.db()?.execute(
        "UPDATE qy_buff SET attach_time=attach_time-400 WHERE role=?1 AND buff=1",
        [role],
    )?;
    let expired = env.reply("CS_BUFF_SYNC", json!({}), "SC_BUFF_SYNC")?;
    assert!(
        rows(&expired, "data").is_empty(),
        "elapsed time-only buff must be removed"
    );
    Ok(())
}

#[test]
fn play_ids_do_not_saturate_sweep_notifies_and_abyss_exact_threshold_awards_star() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // 1) Dungeon play_id does not clamp to u32::MAX, and sweep emits SC_DUNGEONS_DATA_NTF.
    let entered = env.reply(
        "CS_DUNGEONS_ENTER",
        json!({"dungeons_id": 207004u64, "reward_select_drop_id": 606001, "continuous_times": 1}),
        "SC_DUNGEONS_ENTER",
    )?;
    assert_eq!(i(&entered, "result"), 0);
    let dungeon_play_id: i64 = env.game.db()?.query_row(
        "SELECT play_id FROM qy_dungeon_active WHERE role=?1",
        [role],
        |r| r.get(0),
    )?;
    assert!(
        (1..4_294_967_295).contains(&dungeon_play_id),
        "dungeon play_id must not saturate to u32::MAX: got {dungeon_play_id}"
    );
    env.reply(
        "CS_DUNGEONS_FINISH",
        json!({"dungeons_id": 207004u64, "victory": true}),
        "SC_DUNGEONS_FINISH",
    )?;
    let sweep_req = env.game.catalog().reply(
        "CS_DUNGEONS_SWEEP_REQ",
        &json!({"dungeons_id": 207004u64, "count": 1}),
    )?;
    let sweep_envelopes = env.game.process(sweep_req, 123456789, 31214)?;
    let mut saw_sweep_rsp = false;
    let mut saw_data_ntf = false;
    for e in &sweep_envelopes {
        let name = env.game.catalog().commands[&e.command()?].name.as_str();
        if name == "SC_DUNGEONS_SWEEP_RSP" {
            let body = env
                .game
                .catalog()
                .decode(env.game.catalog().command_type(e.command()?)?, &e.body)?;
            assert_eq!(i(&body, "result"), 0);
            saw_sweep_rsp = true;
        } else if name == "SC_DUNGEONS_DATA_NTF" {
            saw_data_ntf = true;
        }
    }
    assert!(saw_sweep_rsp && saw_data_ntf, "sweep must emit SC_DUNGEONS_DATA_NTF");

    // 2) Wanted play_id does not saturate to u32::MAX.
    let wanted = env.reply(
        "CS_ENTER_WANTED",
        json!({"id": 10101, "character_ids": []}),
        "SC_ENTER_WANTED",
    )?;
    assert_eq!(i(&wanted, "result"), 0);
    let wanted_play_id: i64 = env.game.db()?.query_row(
        "SELECT play_id FROM qy_wanted_state WHERE role=?1",
        [role],
        |r| r.get(0),
    )?;
    assert!(
        (1..4_294_967_295).contains(&wanted_play_id),
        "wanted play_id must not saturate to u32::MAX: got {wanted_play_id}"
    );
    env.reply("CS_WANTED_LEAVE", json!({"wanted_id": 10101}), "SC_WANTED_LEAVE")?;

    // 3) Abyss play_id does not saturate and finishing at exact CostTime*1000 still earns the star.
    let tightest_ms = {
        let layer_row = env
            .game
            .content
            .table("abyss", "p_abysslayertable")
            .iter()
            .find(|r| i(r, "AbyssID") == 1000 && i(r, "LayerIndex") == 1)
            .context("abyss 1000 layer 1 missing")?;
        numbers(layer_row, "TargetTasks")
            .into_iter()
            .filter_map(|id| env.game.content.row("abyss", "p_abysstargettasktable", id))
            .map(|r| i(r, "CostTime") * 1000)
            .min()
            .context("abyss layer 1 target tasks missing")?
    };
    let abyss_enter = env.reply(
        "CS_REQ_ABYSS_ENTER",
        json!({"abyss_id": 1000, "layer": 1, "room": 1}),
        "SC_RES_ABYSS_ENTER",
    )?;
    assert_eq!(i(&abyss_enter, "result"), 0);
    let progress = env.reply(
        "CS_REQ_ABYSS_PROGRESS_UPDATE",
        json!({"abyss_id": 1000, "layer": 1, "room": 1, "finish_time": tightest_ms as u64}),
        "SC_RES_ABYSS_PROGRESS_UPDATE",
    )?;
    assert_eq!(i(&progress, "result"), 0);
    let abyss_play_id = i(&progress, "play_id");
    assert!(
        (1..4_294_967_295).contains(&abyss_play_id),
        "abyss play_id must not saturate to u32::MAX: got {abyss_play_id}"
    );
    let finished = env.reply(
        "CS_REQ_ABYSS_FINISH",
        json!({"abyss_id": 1000, "task_finish": [100101, 100102, 100103], "finish_reason": 0, "is_win": true}),
        "SC_RES_ABYSS_FINISH",
    )?;
    assert_eq!(i(&finished, "result"), 0);
    assert_eq!(
        i(&finished, "cur_star"),
        3,
        "clearing at exact threshold millisecond must award all 3 stars"
    );
    Ok(())
}

#[test]
fn collection_random_non_negative_and_dynamic_destroy_returns_full_item() -> Result<()> {
    let mut env = TestGame::new()?;
    for _ in 0..200 {
        let pick = env.game.collection_random(7)?;
        assert!(
            (0..7).contains(&pick),
            "collection_random must always return a non-negative index in 0..bound, got {pick}"
        );
    }
    let container_template = {
        let container = env
            .game
            .content
            .table("collection", "p_collectiontable")
            .iter()
            .find(|r| i(r, "CollectionDropID") > 0 && flag(r, "AutoDestroy"))
            .context("no authored container template")?;
        i(container, "ID")
    };
    let uniq_id = {
        let object = env
            .game
            .content
            .table("collection", "p_worldcollectobjtable")
            .iter()
            .find(|r| i(r, "TemplateID") == container_template)
            .context("no world container object")?;
        i(object, "ID")
    };
    let opened = env.call("CS_COLLECTION_OPERATE", json!({"uniq_id": uniq_id, "op": 1}))?;
    let spawned_uid = opened
        .iter()
        .find_map(|r| rows(r, "ntf_list").first().map(|item| i(item, "uniq_id")))
        .context("container scatter did not spawn a child collectible")?;
    let destroyed = env.reply(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": spawned_uid, "op": 2}),
        "SC_COLLECTION_OPERATE",
    )?;
    assert_eq!(i(&destroyed, "result"), 0);
    assert_eq!(i(&destroyed["collection_item"], "uniq_id"), spawned_uid);
    assert_eq!(i(&destroyed["collection_item"], "status"), 3);
    assert!(
        i(&destroyed["collection_item"], "cfg_id") > 0,
        "dynamic destroy reply must include full collectible metadata"
    );
    Ok(())
}

#[test]
fn shops_unlock_food_and_condition_gated_port_shop() -> Result<()> {
    let mut env = TestGame::new()?;
    // Food shop 201 (`NeedDecSatiety = true`) is ready and purchasable.
    let food = env.reply("CS_SHOP_GOODS", json!({"shop_id": 201}), "SC_SHOP_GOODS")?;
    assert_eq!(i(&food, "result"), 0);
    let good_201 = rows(&food, "goods")
        .iter()
        .find(|g| i(g, "id") == 20100001)
        .context("food shop good 20100001 missing")?;
    assert_eq!(good_201["precond_met"], true);
    env.game.admin_command("/give 1 5000")?;
    let buy_food = env.reply(
        "CS_SHOP_BUY",
        json!({"shop_id": 201, "goods": [{"id": 20100001, "num": 1}]}),
        "SC_SHOP_BUY",
    )?;
    assert_eq!(i(&buy_food, "result"), 0);

    // Argent Port shop 302 (`UnlockCondition = 415002101`) is locked until condition unlocks.
    let port_locked = env.reply("CS_SHOP_GOODS", json!({"shop_id": 302}), "SC_SHOP_GOODS")?;
    assert_eq!(i(&port_locked, "result"), 0);
    let good_302_locked = rows(&port_locked, "goods")
        .iter()
        .find(|g| i(g, "id") == 30201028)
        .context("port shop good 30201028 missing")?;
    assert_eq!(good_302_locked["precond_met"], false);

    env.game.unlock("condition", 415002101)?;
    let port_open = env.reply("CS_SHOP_GOODS", json!({"shop_id": 302}), "SC_SHOP_GOODS")?;
    let good_302_open = rows(&port_open, "goods")
        .iter()
        .find(|g| i(g, "id") == 30201028)
        .context("port shop good 30201028 missing")?;
    assert_eq!(good_302_open["precond_met"], true);
    env.game.admin_command("/give 21100008 20000")?;
    let buy_port = env.reply(
        "CS_SHOP_BUY",
        json!({"shop_id": 302, "goods": [{"id": 30201028, "num": 1}]}),
        "SC_SHOP_BUY",
    )?;
    assert_eq!(i(&buy_port, "result"), 0);
    Ok(())
}

#[test]
fn progression_events_unlock_guide_features_and_track_dungeon_abyss_wanted_affinity() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // Clear pre-seeded tutorial guide state so we test fresh live feature unlock.
    env.game
        .db()?
        .execute("DELETE FROM qy_guide_state WHERE role=?1", [role])?;
    env.game.db()?.execute(
        "DELETE FROM qy_unlock WHERE role=?1 AND kind='feature' AND id IN (45, 72)",
        [role],
    )?;

    // Prime feature snapshot so live feature-unlock notifications fire.
    let before = env.reply("CS_UNLOCK_DATA_GET", json!({}), "SC_UNLOCK_DATA_GET")?;
    assert!(
        !rows(&before, "unlock_feature_list")
            .iter()
            .any(|f| i(f, "feature_id") == 72 || i(f, "feature_id") == 45)
    );

    // Completing guide group 1002 satisfies GES_GuideGroup -> unlocks feature 72 live.
    let ntf_72 = env.reply(
        "CS_ROOKIE_GUIDE_STEP_COMPLETE_REQ",
        json!({"guide_id": 1002, "step_id": 0}),
        "SC_UNLOCK_FEATURE_UPDATE_NTF",
    )?;
    assert!(
        rows(&ntf_72, "unlock_feature_list")
            .iter()
            .any(|f| i(f, "feature_id") == 72),
        "completing guide 1002 must live-unlock feature 72 via GES_GuideGroup"
    );

    // Completing guide group 1009 satisfies GES_Guide(2100901) -> unlocks feature 45 live.
    let ntf_45 = env.reply(
        "CS_ROOKIE_GUIDE_STEP_COMPLETE_REQ",
        json!({"guide_id": 1009, "step_id": 0}),
        "SC_UNLOCK_FEATURE_UPDATE_NTF",
    )?;
    assert!(
        rows(&ntf_45, "unlock_feature_list")
            .iter()
            .any(|f| i(f, "feature_id") == 45),
        "completing guide 1009 must live-unlock feature 45 via GES_Guide"
    );

    // Verify dungeon, wanted, abyss, affinity, login-days, and unlock-feature progress queries.
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO qy_dungeon_finish VALUES(?1,310001,2)",
        [role],
    )?;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO qy_abyss_clear VALUES(?1,1000,5,3,1)",
        [role],
    )?;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO qy_wanted_entry VALUES(?1,10101,101,1,4)",
        [role],
    )?;
    let e = env.game.content.systems["enums"]["GlobalEventSub"].clone();
    assert_eq!(
        env.game
            .event_progress(i(&e, "GES_DungeonCount"), &[json!("310001")])?,
        Some(2)
    );
    assert_eq!(
        env.game
            .event_progress(i(&e, "GES_DungeonCount"), &[json!("310001"), json!("310002")])?,
        Some(2)
    );
    assert_eq!(
        env.game
            .event_progress(i(&e, "GES_DungeonTypeCount"), &[json!("17")])?,
        Some(2)
    );
    assert_eq!(
        env.game
            .event_progress(i(&e, "GES_AbyssHighestLayer"), &[json!("1000")])?,
        Some(5)
    );
    assert_eq!(
        env.game
            .event_progress(i(&e, "GES_AbyssTotalStar"), &[json!("1000")])?,
        Some(3)
    );
    assert_eq!(
        env.game
            .event_progress(i(&e, "GES_WantedPosterFinish"), &[json!("10101")])?,
        Some(4)
    );
    assert_eq!(
        env.game
            .event_progress(i(&e, "GES_WantedPosterFinish"), &[json!("0")])?,
        Some(4)
    );
    assert_eq!(
        env.game
            .event_progress(i(&e, "GES_UnlockFeature"), &[json!("72"), json!("45")])?,
        Some(2)
    );
    assert_eq!(
        env.game.event_progress(i(&e, "GES_PlayerLoginDays"), &[])?,
        Some(1)
    );
    Ok(())
}

#[test]
fn battle_pause_log_report_and_fallback_attr_roundtrip() -> Result<()> {
    let mut env = TestGame::new()?;
    let field = i(
        env.game
            .content
            .table("catalog", "c_battlefieldsystemtable")
            .first()
            .context("battle field missing")?,
        "ID",
    );
    let invalid = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_INVALID")?;
    let max = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_MAX")?;
    let kind = *env.game.catalog().enums["msg.EBattleType"]
        .values()
        .filter(|v| **v > invalid && **v < max)
        .min()
        .unwrap();
    let source = env
        .game
        .content
        .enum_value("EnmMonsterFromType", "EMONSTER_FROM_INVALID")?;

    let entered = env.reply(
        "CS_ENTER_BATTLE",
        json!({"battle_type": kind, "battle_field_id": field, "battle_inst_id": 0, "monster_from_type": source, "battle_play_id": 77}),
        "SC_ENTER_BATTLE",
    )?;
    assert_eq!(i(&entered, "ret"), 0);
    let uid = entered["battle_uid"].as_u64().unwrap();

    // Pausing an active battle succeeds; wrong UID fails.
    let paused = env.reply(
        "CS_PAUSE_BATTLE",
        json!({"battle_uid": uid, "battle_type": kind, "battle_field_id": field, "pause": true, "time_stamp": 10}),
        "SC_PAUSE_BATTLE",
    )?;
    assert_eq!(i(&paused, "result"), 0);
    assert_eq!(paused["pause"], true);
    let wrong_pause = env.reply(
        "CS_PAUSE_BATTLE",
        json!({"battle_uid": uid + 99, "battle_type": kind, "battle_field_id": field, "pause": true, "time_stamp": 10}),
        "SC_PAUSE_BATTLE",
    )?;
    assert_ne!(i(&wrong_pause, "result"), 0);

    // Battle log segments are cleanly acknowledged.
    let logged = env.reply(
        "CS_BATTLE_LOG_REPORT",
        json!({"battle_uid": uid, "segment_id": 3}),
        "SC_BATTLE_LOG_REPORT",
    )?;
    assert_eq!(i(&logged, "ret"), 0);
    assert_eq!(i(&logged, "segment_id"), 3);

    // Strict default rejects uncaptured AttributeID; fallback helper synthesizes valid encrypted row.
    let definitions = rows(env.game.content.domain("battle_attributes"), "rows");
    assert!(super::battle::resolve_battle_row(definitions, 999001, false).is_none());
    let synth = super::battle::resolve_battle_row(definitions, 999001, true)
        .context("fallback battle row must be synthesized")?;
    assert_eq!(i(&synth, "AttributeID"), 999001);
    let cipher = super::battle_codec::encrypt(
        env.game.role()? as u64,
        1,
        999001,
        &super::battle_codec::encode_row(&synth)?,
    )?;
    let plain = super::battle_codec::decrypt(env.game.role()? as u64, 1, 999001, &cipher)?;
    let decoded = super::battle_codec::decode_row(&plain)?;
    assert_eq!(i(&decoded, "AttributeID"), 999001);
    assert!(i(&decoded, "MAXHP") > 0);
    Ok(())
}

#[test]
fn unlock_data_evaluates_guide_conditions_teleport_notifies_and_patrol_butler_wind_work() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // 1) CS_UNLOCK_DATA_GET evaluates graphic-guide conditions (301004101 depends on feature 7)
    // and completing guide 20013 live-pushes SC_UNLOCK_CONDITION_UPDATE_NTF with 30306101.
    env.game
        .db()?
        .execute("DELETE FROM qy_unlock WHERE role=?1 AND kind='condition'", [role])?;
    env.game
        .db()?
        .execute("DELETE FROM qy_guide_state WHERE role=?1 AND guide=20013", [role])?;
    env.game.unlock("feature", 7)?;
    let unlock_data = env.reply("CS_UNLOCK_DATA_GET", json!({}), "SC_UNLOCK_DATA_GET")?;
    assert_eq!(i(&unlock_data, "result"), 0);
    assert!(
        numbers(&unlock_data, "unlock_condition_list").contains(&301004101),
        "CS_UNLOCK_DATA_GET must evaluate and return satisfied graphic-guide conditions"
    );
    let cond_ntf = env.reply(
        "CS_ROOKIE_GUIDE_STEP_COMPLETE_REQ",
        json!({"guide_id": 20013, "step_id": 0}),
        "SC_UNLOCK_CONDITION_UPDATE_NTF",
    )?;
    assert!(
        numbers(&cond_ntf, "unlock_condition_list").contains(&30306101),
        "completing guide 20013 must live-push condition 30306101"
    );

    // 2) CS_REQ_UNLOCK_TELEPORT tolerates UDP sync lag (10 m > 3.5 m), unlocks subregion,
    // and pushes SC_UNLOCK_TELEPORT_NTF + SC_UNLOCK_SUB_REGION_NTF.
    env.game.db()?.execute(
        "DELETE FROM qy_unlock WHERE role=?1 AND kind IN ('teleport','subregion')",
        [role],
    )?;
    // Teleport 11142401 is at (47061.05, 26345.85, 38145.10) in MapID 100001001004.
    env.game.db()?.execute(
        "INSERT INTO offline_position VALUES(?1,100001001001,48061,26345,38145) ON CONFLICT(role,map) DO UPDATE SET x=excluded.x,y=excluded.y,z=excluded.z",
        [role],
    )?;
    let req = env.game.catalog().reply(
        "CS_REQ_UNLOCK_TELEPORT",
        &json!({"teleport_id": 11142401u64}),
    )?;
    let replies = env.game.process(req, 123456789, 31214)?;
    let names: Vec<String> = replies
        .iter()
        .map(|e| Ok(env.game.catalog().commands[&e.command()?].name.clone()))
        .collect::<Result<_>>()?;
    assert!(names.iter().any(|n| n == "SC_RES_UNLOCK_TELEPORT"));
    assert!(names.iter().any(|n| n == "SC_UNLOCK_TELEPORT_NTF"));
    assert!(names.iter().any(|n| n == "SC_UNLOCK_SUB_REGION_NTF"));

    // 3) CS_PATROL_MONSTER_POS_REQ succeeds cleanly even when clusters lack Position/Rotation.
    let patrol = env.reply(
        "CS_PATROL_MONSTER_POS_REQ",
        json!({"block_list": [100001001004i64]}),
        "SC_PATROL_MONSTER_POS_RES",
    )?;
    assert_eq!(i(&patrol, "result"), 0);

    // 4) CS_HOUSE_BUTLER_INFO_REQ and Wind Road unlock/query work cleanly.
    let butler = env.reply(
        "CS_HOUSE_BUTLER_INFO_REQ",
        json!({"house_id": 1}),
        "SC_HOUSE_BUTLER_INFO_RSP",
    )?;
    assert_eq!(i(&butler, "result"), 0);
    assert_eq!(i(&butler, "house_id"), 1);

    let wr_unlock = env.reply(
        "CS_REQ_UNLOCK_WIND_ROAD_BY_COST",
        json!({"wind_road_id": 1001u64}),
        "SC_RES_UNLOCK_WIND_ROAD_BY_COST",
    )?;
    assert_eq!(i(&wr_unlock, "result"), 0);
    let wr_list = env.reply(
        "CS_REQ_UNLOCKED_WIND_ROADS",
        json!({}),
        "SC_RES_UNLOCKED_WIND_ROADS",
    )?;
    assert_eq!(i(&wr_list, "result"), 0);
    assert_eq!(rows(&wr_list, "wind_roads").len(), 1);
    Ok(())
}

#[test]
fn belong_world_teleports_unlock_and_appear_in_city_entry_and_region_progress() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // Teleport 11212403 lives in MapID 103001001004 (WorldID 103, BelongWorldID 100, SP_OW_Main).
    let point = env
        .game
        .content
        .row("travel", "p_functionalnpctable_main", 11212403)
        .context("teleport 11212403 missing")?
        .clone();
    let coords = rows(&point["Position"], "items");
    let px = coords[1].as_str().unwrap().parse::<f64>()?.round() as i64;
    let py = coords[2].as_str().unwrap().parse::<f64>()?.round() as i64;
    let pz = coords[3].as_str().unwrap().parse::<f64>()?.round() as i64;

    env.game.db()?.execute(
        "DELETE FROM qy_unlock WHERE role=?1 AND kind IN ('teleport','subregion')",
        [role],
    )?;
    // Walking into sub-world 103 (BelongWorldID=100) sends CS_LOCATION_SYNC with map_id 103001001004.
    env.call(
        "CS_LOCATION_SYNC",
        json!({"map_id": 103001001004u64, "location": {"x": px + 500, "y": py, "z": pz}}),
    )?;

    let req = env.game.catalog().reply(
        "CS_REQ_UNLOCK_TELEPORT",
        &json!({"teleport_id": 11212403u64}),
    )?;
    let replies = env.game.process(req, 123456789, 31214)?;
    let names: Vec<String> = replies
        .iter()
        .map(|e| Ok(env.game.catalog().commands[&e.command()?].name.clone()))
        .collect::<Result<_>>()?;
    assert!(names.iter().any(|n| n == "SC_RES_UNLOCK_TELEPORT"));
    assert!(names.iter().any(|n| n == "SC_UNLOCK_TELEPORT_NTF"));
    assert!(names.iter().any(|n| n == "SC_UNLOCK_SUB_REGION_NTF"));

    // Region progress includes the newly unlocked 103001001 / 103001001004 subregion.
    let progress = env.reply("CS_REQ_REGION_PROGRESS", json!({}), "SC_RES_REGION_PROGRESS")?;
    assert_eq!(i(&progress, "result"), 0);
    assert!(
        rows(&progress, "region_progress").iter().any(|r| {
            i(r, "region_id") == 103001001
                && rows(r, "sub_region_progress")
                    .iter()
                    .any(|s| i(s, "sub_region_id") == 103001001004)
        }),
        "BelongWorldID=100 subregion must appear in SC_RES_REGION_PROGRESS"
    );

    // City map entry includes BelongWorldID=100 unlocked teleports.
    let mut entry = json!({});
    env.game.travel_entry(&mut entry)?;
    assert!(
        numbers(&entry, "unlocked_teleport_id_list").contains(&11212403),
        "city travel_entry must include BelongWorldID=100 unlocked teleports"
    );
    Ok(())
}

#[test]
fn periodic_store_shop_limits_refined_gear_attrs_and_battle_blackboard_work() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // 1) Store monthly item 30004 (Charge_Type=4, Limit_Type=4, Limit_Count=1, Cost=480 of 21100003).
    env.game.admin_command("/give 21100003 2000")?;
    let list = env.reply(
        "CS_STORE_GOODS_LIST_REQ",
        json!({"charge_type": 4}),
        "SC_STORE_GOODS_LIST_RSP",
    )?;
    assert_eq!(i(&list, "result"), 0);
    let g30004 = rows(&list, "goods")
        .iter()
        .find(|g| i(g, "id") == 30004)
        .context("store good 30004 missing")?;
    assert_eq!(g30004["system_disable"], false);
    assert_eq!(i(g30004, "remaining_count"), 1);

    let buy1 = env.reply(
        "CS_STORE_GOODS_BUY_REQ",
        json!({"charge_type": 4, "id": 30004, "num": 1}),
        "SC_STORE_GOODS_BUY_RSP",
    )?;
    assert_eq!(i(&buy1, "result"), 0);
    let buy2 = env.reply(
        "CS_STORE_GOODS_BUY_REQ",
        json!({"charge_type": 4, "id": 30004, "num": 1}),
        "SC_STORE_GOODS_BUY_RSP",
    )?;
    assert_ne!(i(&buy2, "result"), 0, "monthly store limit must block second buy");

    // 2) Shop periodic-limit item (shop 197, good 19701005: LimitType=4, LimitNum=2, Cost=90 of 21100003).
    let shop197 = env.reply("CS_SHOP_GOODS", json!({"shop_id": 197}), "SC_SHOP_GOODS")?;
    assert_eq!(i(&shop197, "result"), 0);
    if let Some(g) = rows(&shop197, "goods")
        .iter()
        .find(|g| i(g, "id") == 19701005)
    {
        assert_eq!(g["precond_met"], true);
        assert_eq!(i(g, "period_type"), 4);
        assert_eq!(i(g, "period_num"), 0);
        let sbuy1 = env.reply(
            "CS_SHOP_BUY",
            json!({"shop_id": 197, "goods": [{"id": 19701005, "num": 2}]}),
            "SC_SHOP_BUY",
        )?;
        assert_eq!(i(&sbuy1, "result"), 0);
        let sbuy2 = env.reply(
            "CS_SHOP_BUY",
            json!({"shop_id": 197, "goods": [{"id": 19701005, "num": 1}]}),
            "SC_SHOP_BUY",
        )?;
        assert_ne!(i(&sbuy2, "result"), 0, "shop limit must block purchase beyond LimitNum");
    }

    // 3) Refined/enchanted equipment computes base attributes without crashing CS_OUTSIDE_ATTRIB_QUERY.
    let chars = env.game.characters()?;
    let char_inst = i(&chars[0], "inst_id");
    let equip_tid = i(
        env.game
            .content
            .table("economy", "p_mainequipmenttable")
            .iter()
            .find(|r| i(r, "EquipmentLevel") <= i(&chars[0], "level"))
            .context("equipable main equipment missing")?,
        "ID",
    );
    env.game.admin_command(&format!("/give {equip_tid} 1"))?;
    let equip_uid: i64 = env.game.db()?.query_row(
        "SELECT uid FROM qy_equipment WHERE role=?1 AND template=?2 LIMIT 1",
        params![role, equip_tid],
        |r| r.get(0),
    )?;
    let wear = env.reply(
        "CS_EQUIPMENT_WEAR",
        json!({"uid": equip_uid, "owner_uid": char_inst}),
        "SC_EQUIPMENT_WEAR",
    )?;
    assert_eq!(i(&wear, "result"), 0);
    let raw_eq = query(
        env.game.db()?,
        "SELECT data FROM qy_equipment WHERE role=?1 AND uid=?2",
        params![role, equip_uid],
    )?;
    let mut eq_data = env
        .game
        .catalog()
        .decode("msg.CmdEquipmentData", &blob(&raw_eq[0]["data"])?)?;
    eq_data["refine_level_array"] = json!([2]);
    eq_data["enchant_data"] = json!({"slots": []});
    let encoded_eq = env
        .game
        .catalog()
        .encode("msg.CmdEquipmentData", &eq_data)?;
    env.game.db()?.execute(
        "UPDATE qy_equipment SET data=?1 WHERE role=?2 AND uid=?3",
        params![encoded_eq, role, equip_uid],
    )?;
    let attrs = env.reply(
        "CS_OUTSIDE_ATTRIB_QUERY",
        json!({"inst_id": [char_inst]}),
        "SC_OUTSIDE_ATTRIB_QUERY",
    )?;
    assert_eq!(i(&attrs, "result"), 0);
    assert!(!rows(&attrs, "data").is_empty());

    // 4) CS_ENTER_BATTLE supports non-zero blackboard_group and echoes persisted blackboard_chars.
    let bb_upd = env.reply(
        "CS_BLACKBOARD_UPDATE_REQ",
        json!({"group_id": 5, "chars": [{"char_uid": char_inst as u64, "entries": [{"key": b"hp", "value": 0.9}]}]}),
        "SC_BLACKBOARD_UPDATE_RSP",
    )?;
    assert_eq!(i(&bb_upd, "result"), 0);
    let field = i(
        env.game
            .content
            .table("catalog", "c_battlefieldsystemtable")
            .first()
            .context("battle field missing")?,
        "ID",
    );
    let invalid = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_INVALID")?;
    let max = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_MAX")?;
    let kind = *env.game.catalog().enums["msg.EBattleType"]
        .values()
        .filter(|v| **v > invalid && **v < max)
        .min()
        .unwrap();
    let source = env
        .game
        .content
        .enum_value("EnmMonsterFromType", "EMONSTER_FROM_INVALID")?;
    let entered = env.reply(
        "CS_ENTER_BATTLE",
        json!({"battle_type": kind, "battle_field_id": field, "battle_inst_id": 0, "monster_from_type": source, "blackboard_group": 5, "battle_play_id": 88}),
        "SC_ENTER_BATTLE",
    )?;
    assert_eq!(i(&entered, "ret"), 0);
    assert_eq!(i(&entered, "blackboard_group"), 5);
    assert_eq!(rows(&entered, "blackboard_chars").len(), 1);
    Ok(())
}

#[test]
fn letters_deliver_on_affinity_level_and_reply_option_followup() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // Event 5 letter 31150017 triggers at character 1004 affinity level 3;
    // Event 8 follow-up letter 31150030 triggers on replying 31150017 with option 7001.
    env.game.db()?.execute(
        "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,1004,1)",
        [role],
    )?;
    let uid: i64 = env.game.db()?.query_row(
        "SELECT instance FROM qy_character WHERE role=?1 AND character=1004",
        [role],
        |r| r.get(0),
    )?;
    env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    let row = query(
        env.game.db()?,
        "SELECT data FROM qy_affinity WHERE role=?1 AND uid=?2",
        params![role, uid],
    )?;
    let mut info = env
        .game
        .catalog()
        .decode("msg.AffinityInfo", &blob(&row[0]["data"])?)?;
    info["level"] = json!(3);
    let encoded = env.game.catalog().encode("msg.AffinityInfo", &info)?;
    env.game.db()?.execute(
        "UPDATE qy_affinity SET data=?1 WHERE role=?2 AND uid=?3",
        params![encoded, role, uid],
    )?;

    let all = env.reply("CS_LETTER_ALL_REQ", json!({}), "SC_LETTER_ALL_RSP")?;
    assert_eq!(i(&all, "result"), 0);
    assert!(
        rows(&all, "letter_datas")
            .iter()
            .any(|l| i(l, "id") == 31150017),
        "Event 5 affinity letter 31150017 must be delivered at affinity level 3"
    );

    let read = env.reply(
        "CS_LETTER_READ_REQ",
        json!({"letter_id": 31150017}),
        "SC_LETTER_READ_RSP",
    )?;
    assert_eq!(i(&read, "result"), 0);

    let reply_req = env.game.catalog().reply(
        "CS_LETTER_REPLY_REQ",
        &json!({"letter_id": 31150017, "option_id": 7001}),
    )?;
    let reply_envelopes = env.game.process(reply_req, 123456789, 31214)?;
    let mut saw_followup_ntf = false;
    for e in &reply_envelopes {
        if env.game.catalog().commands[&e.command()?].name == "SC_LETTER_RECV_NTF" {
            let body = env
                .game
                .catalog()
                .decode(env.game.catalog().command_type(e.command()?)?, &e.body)?;
            if i(&body["letter_data"], "id") == 31150030 {
                saw_followup_ntf = true;
            }
        }
    }
    assert!(
        saw_followup_ntf,
        "replying to 31150017 with option 7001 must immediately push Event 8 follow-up letter 31150030"
    );
    Ok(())
}

#[test]
fn world_skill_level_unlocks_horse_feature_50_teleport_objectives_and_default_vehicle_equip()
-> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // 1) Upgrading Riding Skill Tree node 1001 to level 1 satisfies GES_WorldSkillNodeLevel
    // level-row ID 10011, unlocking Feature 50 (ClientSystemType=4, horse mount) live.
    env.game.db()?.execute(
        "DELETE FROM qy_unlock WHERE role=?1 AND kind='feature' AND id=50",
        [role],
    )?;
    env.game.db()?.execute(
        "DELETE FROM qy_world_skill_node WHERE role=?1 AND node=1001",
        [role],
    )?;
    let before = env.reply("CS_UNLOCK_DATA_GET", json!({}), "SC_UNLOCK_DATA_GET")?;
    assert!(
        !rows(&before, "unlock_feature_list")
            .iter()
            .any(|f| i(f, "feature_id") == 50),
        "Feature 50 should be locked before node 1001 level 1"
    );
    env.game.admin_command("/give 22100001 5")?;
    let upgrade_req = env.game.catalog().reply(
        "CS_WORLD_SKILL_TREE_UPGRADE_NODE_REQ",
        &json!({"tree_type": 2, "node_id": 1001}),
    )?;
    let upgrade_replies = env.game.process(upgrade_req, 123456789, 31214)?;
    let mut pushed_feature_50 = false;
    for e in &upgrade_replies {
        if env.game.catalog().commands[&e.command()?].name == "SC_UNLOCK_FEATURE_UPDATE_NTF" {
            let body = env
                .game
                .catalog()
                .decode(env.game.catalog().command_type(e.command()?)?, &e.body)?;
            if rows(&body, "unlock_feature_list")
                .iter()
                .any(|f| i(f, "feature_id") == 50)
            {
                pushed_feature_50 = true;
            }
        }
    }
    assert!(
        pushed_feature_50,
        "upgrading Riding Tree node 1001 to level 1 must immediately push Feature 50 unlock"
    );

    // 2) GES_TeleportPoint and GES_AccumulativedTeleportPoint honor unlocked teleports.
    env.game.unlock("teleport", 11112401)?;
    let newbie = env.reply(
        "CS_NEWBIE_GET_DATA_REQUEST",
        json!({}),
        "SC_NEWBIE_GET_DATA_RESPONSE",
    )?;
    let n102 = rows(&newbie, "newbies")
        .iter()
        .find(|r| i(r, "newbie_id") == 102)
        .context("newbie 102 missing")?;
    assert_eq!(n102["is_finish"], true);

    // 3) Owning a vehicle without prior manual selection defaults equipped to first owned vehicle+skin,
    // while explicit CS_VEHICLE_CHANGE_REQ(0, 0) unequips it cleanly.
    env.game.admin_command("/give 22300001 1")?;
    let vdata = env.reply("CS_VEHICLE_DATA_REQ", json!({}), "SC_VEHICLE_DATA_RSP")?;
    assert_eq!(i(&vdata, "result"), 0);
    assert_eq!(i(&vdata["equipped"], "id"), 1001);
    assert_eq!(i(&vdata["equipped"], "skin_id"), 201001001);

    let unequip = env.reply(
        "CS_VEHICLE_CHANGE_REQ",
        json!({"uid": 0, "skin_id": 0}),
        "SC_VEHICLE_CHANGE_RSP",
    )?;
    assert_eq!(i(&unequip, "result"), 0);
    let after_unequip = env.reply("CS_VEHICLE_DATA_REQ", json!({}), "SC_VEHICLE_DATA_RSP")?;
    assert_eq!(i(&after_unequip["equipped"], "uid"), 0);
    Ok(())
}

#[test]
fn remaining_objectives_signin_holdlimit_clamp_and_level_letters_work() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // 1) Sign-in Day 2 (character 11051008 -> awaken 11801008) succeeds cleanly even when
    // 11801008 is already at HoldLimit (999) from /give all, instead of soft-locking Days 2..10.
    env.game.admin_command("/give 11051008 1")?;
    env.game.admin_command("/give 11801008 999")?;
    let today = super::gacha::day(
        crate::now() as i64,
        i(env.game.content.domain("events_policy"), "reset_offset_minutes"),
    );
    env.game.db()?.execute(
        "INSERT INTO local_feature_setting(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![
            format!("signin_attendance_{role}_1001"),
            serde_json::to_vec(&json!({"days": 2, "date": today}))?
        ],
    )?;
    let claimed = env.reply(
        "CS_SIGNIN_ACTIVITY_REWARD",
        json!({"activity_id": 1001}),
        "SC_SIGNIN_ACTIVITY_REWARD",
    )?;
    assert_eq!(i(&claimed, "result"), 0);
    assert_eq!(i(&claimed, "day"), 2);

    // 2) Event 6 welcome letter 31150001 (level >= 1) delivers automatically, while level-90
    // unreleased letter 31150002 stays gated.
    let letters = env.reply("CS_LETTER_ALL_REQ", json!({}), "SC_LETTER_ALL_RSP")?;
    assert_eq!(i(&letters, "result"), 0);
    let letter_ids: Vec<i64> = rows(&letters, "letter_datas")
        .iter()
        .map(|l| i(l, "id"))
        .collect();
    assert!(letter_ids.contains(&31150001), "level-1 welcome letter must deliver");
    assert!(!letter_ids.contains(&31150002), "level-90 letter must stay gated");

    // 3) Newly wired GlobalEventSub evaluators advance Phase Plan / Achievement / Activity tasks:
    // - GES_UnlockSubRegionTeleportPoint (20401: 4 teleports in 100001004*)
    for tp in [11412401, 11412403, 11422401, 11422402] {
        env.game.unlock("teleport", tp)?;
    }
    // - GES_FinishTaskTagCount (20102: tag 12 -> 1 POI quest)
    let tag12_task = env
        .game
        .content
        .table("catalog", "p_taskslist_poiquest")
        .iter()
        .find(|t| super::economy::numbers(t, "tag").contains(&12))
        .map(|t| i(t, "ID"))
        .context("tag-12 POI quest missing")?;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,2,?2,0,1,1)",
        params![role, tag12_task],
    )?;
    // - GES_AddItemShowType (50119: ShowType 34 vehicle skin -> 1)
    env.game.admin_command("/give 22300001 1")?;
    // - GES_InteriorCollectFurniture (30311: >= 1 furniture)
    let furn_item = env
        .game
        .content
        .table("catalog", "p_itemtable")
        .iter()
        .find(|r| i(r, "UseType") == env.game.effect("ConvertFurniture"))
        .map(|r| i(r, "ID"))
        .context("furniture item missing")?;
    env.game.admin_command(&format!("/give {furn_item} 1"))?;
    // - GES_StaminaCost (11204: 240 stamina spent)
    env.game.db()?.execute(
        "INSERT INTO local_feature_setting(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![format!("stamina_spent_{role}"), b"240".to_vec()],
    )?;
    let ach = env.reply("CS_ACHIEVEMENT_QUERY", json!({}), "SC_ACHIEVEMENT_QUERY")?;
    assert_eq!(i(&ach, "result"), 0);
    let ach_list = rows(&ach["data"], "achievement_list");
    for expected_done in [20401, 20102, 50119, 30311] {
        let row = ach_list
            .iter()
            .find(|a| i(a, "achievement_id") == expected_done)
            .with_context(|| format!("achievement {expected_done} missing"))?;
        assert!(
            i(row, "finish_time") > 0,
            "achievement {expected_done} must complete: {row}"
        );
    }
    let act = env.reply(
        "CS_TASK_ACTIVITY_DATA_REQ",
        json!({"activity_id": 1002}),
        "SC_TASK_ACTIVITY_DATA_RSP",
    )?;
    if i(&act, "result") == 0
        && let Some(t11204) = rows(&act, "activity_data")
            .iter()
            .find(|t| i(t, "activity_task_id") == 11204)
    {
        assert_eq!(t11204["is_finished"], true);
    }
    Ok(())
}

#[test]
fn story_map_exit_clears_stale_registered_battle_instead_of_trapping_player() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // Place player inside parallel story dungeon 213001001001 at step 11004073 (exit to 100001001001).
    env.game.map = 213001001001;
    env.game.db()?.execute(
        "UPDATE qy_player SET map=213001001001 WHERE id=?1",
        [role],
    )?;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,11004,11004073,1,0)",
        [role],
    )?;

    // Register a scripted story battle that transitions directly to cutscene without CS_LEAVE_BATTLE.
    let invalid = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_INVALID")?;
    let max = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_MAX")?;
    let kind = *env.game.catalog().enums["msg.EBattleType"]
        .values()
        .filter(|v| **v > invalid && **v < max)
        .min()
        .unwrap();
    let source = env
        .game
        .content
        .enum_value("EnmMonsterFromType", "EMONSTER_FROM_INVALID")?;
    let entered = env.reply(
        "CS_ENTER_BATTLE",
        json!({"battle_type": kind, "battle_field_id": 1000105, "battle_inst_id": 0, "monster_from_type": source, "battle_play_id": 21300301}),
        "SC_ENTER_BATTLE",
    )?;
    assert_eq!(i(&entered, "ret"), 0);
    assert!(env.game.battles.active());

    // Authorized story exit to 100001001001 must clear the stale battle and admit the map exit.
    let exit_map = env.reply(
        "CS_ENTER_MAP",
        json!({"role_id": role, "map_id": 100001001001u64}),
        "SC_ENTER_MAP",
    )?;
    assert_eq!(i(&exit_map, "result"), 0);
    assert!(!env.game.battles.active());
    let fin = env.reply(
        "CS_FIN_ENTER_MAP",
        json!({"role_id": role, "map_id": 100001001001u64}),
        "SC_FIN_ENTER_MAP",
    )?;
    assert_eq!(i(&fin, "result"), 0);
    assert!(env.game.quest(1, 11004)?.unwrap().1);
    Ok(())
}

#[test]
fn proactive_map_and_dungeon_temporary_teams_load_from_authored_tables() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // 1. Story map 213001001001 (Quest 11004) carries MapTeamId=7 -> ENM_TMP_TEAM_TYPE_MAP must succeed.
    env.game.map = 213001001001;
    let map_kind = env
        .game
        .content
        .enum_value("EnmTmpTeamType", "ENM_TMP_TEAM_TYPE_MAP")?;
    let map_rsp = env.reply(
        "CS_SET_TMP_TEAM_REQ",
        json!({"team_type": map_kind, "team_src": {"src": 213001001001u64, "src_ext": 0}}),
        "SC_SET_TMP_TEAM_RSP",
    )?;
    assert_eq!(i(&map_rsp, "result"), 0, "MapTeamId=7 must activate");
    assert_eq!(i(&map_rsp["cur_team"]["team_data"], "team_id"), 7);
    assert!(!rows(&map_rsp["cur_team"]["team_data"], "member_data").is_empty());

    // 2. Character trial dungeon 301001 (group 30001, UnlockCondition=0) is open and TmpTeamID=1001001 activates.
    env.game.map = 100001001001;
    let entered = env.reply(
        "CS_DUNGEONS_ENTER",
        json!({"dungeons_id": 301001u64, "reward_select_drop_id": 0, "continuous_times": 1}),
        "SC_DUNGEONS_ENTER",
    )?;
    assert_eq!(i(&entered, "result"), 0, "trial dungeon group 30001 must be open");
    let dg_kind = env
        .game
        .content
        .enum_value("EnmTmpTeamType", "ENM_TMP_TEAM_TYPE_DUNGEON")?;
    let dg_rsp = env.reply(
        "CS_SET_TMP_TEAM_REQ",
        json!({"team_type": dg_kind, "team_src": {"src": 301001u64, "src_ext": 0}}),
        "SC_SET_TMP_TEAM_RSP",
    )?;
    assert_eq!(i(&dg_rsp, "result"), 0, "dungeon TmpTeamID=1001001 must activate");
    assert_eq!(i(&dg_rsp["cur_team"]["team_data"], "team_id"), 1001001);

    // 3. Leaving a dungeon map back to city clears stale qy_dungeon_active so next dungeon never hits DUNGEONS_IN.
    env.game.map = 203001001001;
    let back = env.reply(
        "CS_ENTER_MAP",
        json!({"role_id": role, "map_id": 100001001001u64}),
        "SC_ENTER_MAP",
    )?;
    assert_eq!(i(&back, "result"), 0);
    let fin = env.reply(
        "CS_FIN_ENTER_MAP",
        json!({"role_id": role, "map_id": 100001001001u64}),
        "SC_FIN_ENTER_MAP",
    )?;
    assert_eq!(i(&fin, "result"), 0);
    let active = query(
        env.game.db()?,
        "SELECT dungeon FROM qy_dungeon_active WHERE role=?1",
        [role],
    )?;
    assert!(active.is_empty(), "stale dungeon session must clear on city return");
    Ok(())
}

#[test]
fn proactive_case_stage_advance_4_clue_mode_2_and_book_21800001_work() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // 1. Main Story Case 1006: stages 1006104..1006108 have StageAdvanceType=4 and CluePutType=2.
    env.game.case_unlock(1006)?;
    env.game.case_advance_task(1006, 1006102)?;
    for clue in 1006201..=1006203 {
        env.game.case_grant_clue(clue)?;
        let put = env.reply(
            "CS_CASE_CLUE_PUT",
            json!({"clues": [{"clue_id": clue, "node_id": 0}]}),
            "SC_CASE_CLUE_PUT",
        )?;
        assert_eq!(i(&put, "result"), 0);
    }
    assert!(env.game.case_finished_stage(1006, 1006103)?);
    env.game.case_advance_task(1006, 10061030)?;
    for clue in 1006204..=1006212 {
        env.game.case_grant_clue(clue)?;
        let put = env.reply(
            "CS_CASE_CLUE_PUT",
            json!({"clues": [{"clue_id": clue, "node_id": 0}]}),
            "SC_CASE_CLUE_PUT",
        )?;
        assert_eq!(i(&put, "result"), 0);
    }
    assert!(
        env.game.case_finished_stage(1006, 1006108)?,
        "StageAdvanceType=4 must advance Case 1006 through 1006108"
    );

    // 2. st=17 (wait_owned_case_clue) with mode p2='2' (OR) in Quest 81607 step 81607002.
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,81607,81607002,1,0)",
        [role],
    )?;
    env.game.case_unlock(2018)?;
    env.game.case_grant_clue(2018205)?;
    env.game.quest_pump()?;
    let progressed = query(
        env.game.db()?,
        "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=1 AND task=81607 AND action=8160700200",
        [role],
    )?;
    assert_eq!(progressed.first().map(|r| i(r, "progress")), Some(1));

    // 3. st=27 (wait_book_read) + CS_URBAN_MEMORY_READ_BOOK_REQUEST for ShowType=21 item 21800001 (Quest 41004).
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,41004,41004007,1,0)",
        [role],
    )?;
    env.game.db()?.execute(
        "INSERT INTO offline_inventory VALUES(?1,21800001,1) ON CONFLICT(role,item) DO UPDATE SET count=1",
        [role],
    )?;
    let read_rsp = env.reply(
        "CS_URBAN_MEMORY_READ_BOOK_REQUEST",
        json!({"book_item_id": 21800001}),
        "SC_URBAN_MEMORY_READ_BOOK_RESPONSE",
    )?;
    assert_eq!(i(&read_rsp, "result"), 0);
    env.game.quest_pump()?;
    let book_prog = query(
        env.game.db()?,
        "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=1 AND task=41004 AND action=4100400700",
        [role],
    )?;
    assert_eq!(book_prog.first().map(|r| i(r, "progress")), Some(1));
    Ok(())
}

#[test]
fn proactive_st4_travel_battle_eviction_lockpicking_and_liquid_collect_work() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    // 1. st=4 map transition (Quest 11008 step 1100775: MapID=214 -> target 214001001001).
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,11008,1100775,1,0)",
        [role],
    )?;
    let enter_214 = env.reply(
        "CS_ENTER_MAP",
        json!({"role_id": role, "map_id": 214001001001u64}),
        "SC_ENTER_MAP",
    )?;
    assert_eq!(i(&enter_214, "result"), 0, "st=4 story transition must be authorized");
    let fin_214 = env.reply(
        "CS_FIN_ENTER_MAP",
        json!({"role_id": role, "map_id": 214001001001u64}),
        "SC_FIN_ENTER_MAP",
    )?;
    assert_eq!(i(&fin_214, "result"), 0);

    // 2. Battle registration evicts oldest stale encounter beyond 16 instead of failing.
    let field = i(
        &env.game
            .content
            .table("catalog", "c_battlefieldsystemtable")[0],
        "ID",
    );
    let invalid = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_INVALID")?;
    let max = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_MAX")?;
    let kind = *env.game.catalog().enums["msg.EBattleType"]
        .values()
        .filter(|v| **v > invalid && **v < max)
        .min()
        .unwrap();
    let source = env
        .game
        .content
        .enum_value("EnmMonsterFromType", "EMONSTER_FROM_INVALID")?;
    for play in 1..=18u64 {
        let rsp = env.reply(
            "CS_ENTER_BATTLE",
            json!({"battle_type": kind, "battle_field_id": field, "battle_inst_id": 0, "monster_from_type": source, "battle_play_id": play}),
            "SC_ENTER_BATTLE",
        )?;
        assert_eq!(i(&rsp, "ret"), 0, "battle {play} must succeed via eviction");
    }

    // 3. CS_LOCK_PICKING_DATA_REQ responds cleanly.
    let lp = env.reply("CS_LOCK_PICKING_DATA_REQ", json!({}), "SC_LOCK_PICKING_DATA_RSP")?;
    assert_eq!(i(&lp, "result"), 0);

    // 4. Silver-liquid world object (template 2020021, LiquidValue=[1, 5000]) collects cleanly.
    let liq = env.reply(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": 100121001u64, "op": 1}),
        "SC_COLLECTION_OPERATE",
    )?;
    assert_eq!(i(&liq, "result"), 0);
    Ok(())
}

#[test]
fn savepoint_unlock_sync_and_empty_scattered_child_succeed() -> Result<()> {
    let mut env = TestGame::new()?;
    env.game.map = 100001001001;
    env.game.phase = Phase::Entered;

    // 1. Same-world savepoint unlock + sync succeeds even with stale/absent offline_position (no 207).
    let sp_unlock = env.reply(
        "CS_SAVEPOINT_UNLOCK",
        json!({"savepoint_id": 17020023u64}),
        "SC_SAVEPOINT_UNLOCK",
    )?;
    assert_eq!(i(&sp_unlock, "result"), 0);
    let sp_sync = env.reply(
        "CS_SAVEPOINT_SYNC",
        json!({"savepoint_id": 17020023u64}),
        "SC_SAVEPOINT_SYNC",
    )?;
    assert_eq!(i(&sp_sync, "result"), 0);

    // 2. Scattered chest child without authored DropID (e.g. 12020) collects cleanly (no error 100).
    let container_template = {
        let c = env
            .game
            .content
            .table("collection", "p_collectiontable")
            .iter()
            .find(|r| i(r, "CollectionDropID") == 9001 && flag(r, "AutoDestroy"))
            .context("no 9001 container template")?;
        i(c, "ID")
    };
    let container_uid = {
        let o = env
            .game
            .content
            .table("collection", "p_worldcollectobjtable")
            .iter()
            .find(|o| {
                i(o, "TemplateID") == container_template
                    && env.game.collection_status(i(o, "ID")).unwrap_or(0) == 1
            })
            .context("no unlocked 9001 container placement")?;
        i(o, "ID")
    };
    let scattered = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": container_uid, "op": 1}),
    )?;
    let empty_child_uid = scattered
        .iter()
        .find_map(|m| {
            rows(m, "ntf_list")
                .iter()
                .find(|c| {
                    env.game
                        .content
                        .row("collection", "p_collectiontable", i(c, "cfg_id"))
                        .is_some_and(|t| numbers(t, "DropID").is_empty())
                })
                .map(|c| i(c, "uniq_id"))
        })
        .context("expected scattered child without DropID")?;
    let empty_pick = env.reply(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": empty_child_uid, "op": 1}),
        "SC_COLLECTION_OPERATE",
    )?;
    assert_eq!(i(&empty_pick, "result"), 0);
    assert_eq!(i(&empty_pick["collection_item"], "status"), 3);

    // 3. Lock-picking action with durability consumption persists cleanly (4-param SQL, no rusqlite error).
    if let Some(lock_row) = env
        .game
        .content
        .table("collection", "p_lockinstancetable")
        .iter()
        .find(|r| flag(r, "IsConsumeLockPin"))
    {
        let lock_id = i(lock_row, "ID");
        let picked = env.reply(
            "CS_LOCK_PICKING_ACTION_REQ",
            json!({"lock_instance_id": lock_id, "durability_consume": 25, "is_success": false}),
            "SC_LOCK_PICKING_ACTION_RSP",
        )?;
        assert_eq!(i(&picked, "result"), 0);
        assert_eq!(i(&picked["info"]["pin_info"], "durability"), 75);
    }

    // 4. Affinity level reward clamps stackable items at HoldLimit instead of rejecting with FORBIDDEN.
    env.game.admin_command("/give all characters")?;
    let _ = env.reply("CS_REQ_AFFINITY_INFO", json!({}), "SC_RES_AFFINITY_INFO")?;
    let companion = env
        .game
        .characters()?
        .into_iter()
        .find(|c| {
            let cid = i(c, "character_id");
            env.game
                .content
                .table("affinity", "p_affinitylevel")
                .iter()
                .any(|r| i(r, "CharacterID") == cid && i(r, "Level") == 2)
        })
        .context("expected companion with affinity levels")?;
    let char_uid = i(&companion, "inst_id");
    let char_id = i(&companion, "character_id");
    let raw_aff = query(
        env.game.db()?,
        "SELECT data FROM qy_affinity WHERE role=?1 AND uid=?2",
        params![env.game.role()?, char_uid],
    )?;
    let mut aff_data = env
        .game
        .catalog()
        .decode("msg.AffinityInfo", &blob(&raw_aff[0]["data"])?)?;
    aff_data["level"] = json!(2);
    aff_data["claimed_reward_level"] = json!(0);
    env.game.affinity_save(&aff_data)?;
    for row in env
        .game
        .content
        .table("affinity", "p_affinitylevel")
        .iter()
        .filter(|r| i(r, "CharacterID") == char_id && (1..=2).contains(&i(r, "Level")))
    {
        for (item, _) in super::progression::reward_pairs(row, "Reward")? {
            if let Some(d) = env.game.content.item(item)
                && i(d, "UseType") == 0
                && env.game.content.currency(item).is_none()
            {
                let limit = i(d, "HoldLimit");
                env.game.db()?.execute(
                    "INSERT INTO offline_inventory VALUES(?1,?2,?3) ON CONFLICT(role,item) DO UPDATE SET count=excluded.count",
                    params![env.game.role()?, item, limit],
                )?;
            }
        }
    }
    let aff_rsp = env.reply(
        "CS_REQ_AFFINITY_REWARD",
        json!({"char_uid": char_uid}),
        "SC_RES_AFFINITY_REWARD",
    )?;
    assert_eq!(i(&aff_rsp, "result"), 0, "affinity reward must clamp overflow at HoldLimit");
    Ok(())
}
