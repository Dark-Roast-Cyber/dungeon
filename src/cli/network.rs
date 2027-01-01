//! `dungeon network`: show or change what a dungeon can reach.

use super::*;
use settings::NetworkChoice;

/// The options say exactly what changes, so only stopping work is asked about.
pub(super) fn network(name: &str, change: NetworkArgs) -> Result<i32> {
    let asked = change.reset
        || [change.localhost, change.local_network, change.internet]
            .iter()
            .any(Option::is_some)
        || [&change.allow, &change.block, &change.remove]
            .iter()
            .any(|list| !list.is_empty());
    let settings = Settings::load()?;
    if !asked {
        return show(&Env::load(name)?, &settings);
    }
    let existed = exists(name)?;
    let mut env = if existed {
        Env::load(name)?
    } else {
        new_env(name, None, settings.image.clone(), None)?
    };
    let drifted = drifted(&env)?;
    let before = env.network.clone();
    settings::set_network(name, |settings| {
        // `drifted` does not know about a change made since.
        if settings.network(name) != before {
            return Err(Error::new(
                "another command changed the network settings just now. Run this one again",
            ));
        }
        let own = settings.dungeon.get(name).map(|own| own.network.clone());
        let new = apply(&own.unwrap_or_default(), &settings.network, &change)?;
        env.network = settings.with_network(name, &new).network(name);
        env.check_network()?;
        Ok(new)
    })?;
    if existed && env.network == before {
        ui::ok(&format!("It can already reach {}.", before.describe()));
        note_unapplied(&env)?;
        return Ok(0);
    }
    if !env.network.internet {
        ui::warn(
            "Agents need the internet to work, unless their model runs somewhere the dungeon can reach.",
        );
    }
    if !existed {
        env.save()?;
        ssh::ensure_key(&env)?;
        created(&env);
    }
    let done = format!("Dungeon {name:?} can reach {}.", env.network.describe());
    apply_sharing(&env, drifted, Some(&done))?;
    Ok(0)
}

/// This dungeon's own settings after the change.
fn apply(own: &NetworkChoice, all: &NetworkChoice, change: &NetworkArgs) -> Result<NetworkChoice> {
    let mut new = if change.reset {
        NetworkChoice::default()
    } else {
        own.clone()
    };
    for (setting, switch) in [
        (&mut new.localhost, change.localhost),
        (&mut new.local_network, change.local_network),
        (&mut new.internet, change.internet),
    ] {
        if let Some(switch) = switch {
            *setting = Some(switch == Switch::On);
        }
    }
    let elsewhere = |range: &Range, list: &str| {
        Err(Error::new(format!(
            "{range} is on the {list} list for every dungeon. Take it off with `dungeon config set network.{list} --remove {range}`"
        )))
    };
    for range in &change.allow {
        if all.block.contains(range) {
            return elsewhere(range, "block");
        }
    }
    for range in &change.remove {
        let own = own.allow.contains(range) || own.block.contains(range);
        for (list, entries) in [("allow", &all.allow), ("block", &all.block)] {
            if !own && entries.contains(range) {
                return elsewhere(range, list);
            }
        }
    }
    // An address is on one list only: the one it was put on last.
    let gone = [
        change.remove.as_slice(),
        change.allow.as_slice(),
        change.block.as_slice(),
    ]
    .concat();
    for (list, added) in [
        (&mut new.allow, &change.allow),
        (&mut new.block, &change.block),
    ] {
        list.retain(|range| !gone.contains(range));
        list.extend(added);
        list.sort();
        list.dedup();
    }
    Ok(new)
}

fn show(env: &Env, settings: &Settings) -> Result<i32> {
    let own = settings.dungeon.get(&env.name).map(|own| &own.network);
    let all = &settings.network;
    let on = |on: bool| if on { "on" } else { "off" };
    let row = |label: &str, text: &str| ui::row(&format!("{label:<14}"), text);
    // Where a value that is not simply the default comes from.
    let origin = |mine: bool, general: bool| match (mine, general) {
        (true, _) => " (this dungeon)",
        (false, true) => " (every dungeon)",
        (false, false) => "",
    };
    let rules = &env.network;
    for (label, value, mine, general) in [
        (
            "localhost",
            rules.localhost,
            own.and_then(|o| o.localhost),
            all.localhost,
        ),
        (
            "local-network",
            rules.local_network,
            own.and_then(|o| o.local_network),
            all.local_network,
        ),
        (
            "internet",
            rules.internet,
            own.and_then(|o| o.internet),
            all.internet,
        ),
    ] {
        let general = general == Some(false);
        row(
            label,
            &format!("{}{}", on(value), origin(mine.is_some(), general)),
        );
    }
    for (label, list, mine) in [
        ("allow", &rules.allow, own.map(|o| &o.allow)),
        ("block", &rules.block, own.map(|o| &o.block)),
    ] {
        for range in list {
            let mine = mine.is_some_and(|list| list.contains(range));
            row(label, &format!("{range}{}", origin(mine, true)));
        }
    }
    println!("It can reach {}.", rules.describe());
    let _ = note_unapplied(env);
    ui::note(&format!(
        "{} shows how to change it. For every dungeon, use `dungeon config set`.",
        hint(&env.name, "network --help")
    ));
    Ok(0)
}
