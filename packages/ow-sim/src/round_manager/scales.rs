use super::*;

fn portions(total: i32, n: i32) -> impl Iterator<Item = i32> {
    let mut carry = 0;
    (0..n).map(move |_| {
        carry += total % n;
        let extra = i32::from(carry >= n);
        carry %= n;
        total / n + extra
    })
}

pub(super) fn equalize_team_health(ctx: &mut GameCtx<'_>, id: TaskId) -> Result {
    let mut living_teams_per_alliance = [0; 6];
    let mut total = 0i32;
    for t in &ctx.state.teams.roster {
        let h = turn::health(t);
        if !t.eliminated && h > 0 {
            living_teams_per_alliance[t.alliance_index] += 1;
            total = total.wrapping_add(h)
        }
    }
    let n = if ctx.logic() >= 44 {
        living_teams_per_alliance
            .iter()
            .filter(|&&c| c != 0)
            .count()
    } else {
        ctx.state.teams.inventories.len()
    };
    if n == 0 {
        return Err(StepError::Fatal("no alliance for health redistribution"));
    }
    let per_alliance = total / i32::try_from(n).unwrap();
    let processed_alliance_count = if ctx.logic() >= 57 {
        ctx.state.teams.inventories.len()
    } else {
        n
    };
    for (a, members) in living_teams_per_alliance
        .into_iter()
        .enumerate()
        .take(processed_alliance_count)
    {
        let mut team_health_shares = portions(per_alliance, members);
        for i in 0..ctx.state.teams.roster.len() {
            let t = &ctx.state.teams.roster[i];
            if t.alliance_index != a || t.eliminated || turn::health(t) <= 0 {
                continue;
            }
            let live = t.worms.iter().filter(|w| w.health > 0).count();
            let mut health = portions(
                team_health_shares.next().unwrap(),
                i32::try_from(live).unwrap(),
            );
            for j in 0..t.worms.len() {
                let worm = &mut ctx.state.teams.roster[i].worms[j];
                if worm.health <= 0 {
                    continue;
                }
                let before = core::mem::replace(&mut worm.health, health.next().unwrap());
                let loss = before - worm.health;
                if loss > 0 {
                    ctx.round_manager(
                        &mut crate::messages::EnergyLoss {
                            team: i32::try_from(i + 1).unwrap(),
                            slot: i32::try_from(j + 1).unwrap(),
                            amount: loss,
                            credit: 1,
                        }
                        .message(id),
                    )?
                }
            }
        }
    }
    Ok(())
}
