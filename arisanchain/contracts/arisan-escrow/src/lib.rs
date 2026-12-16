//! ArisanChain — rotating savings (arisan / ROSCA) escrow on Soroban.
//!
//! One contract instance = one arisan group.
//!
//! Flow:
//! 1. The organizer deploys with the token (e.g. the native XLM SAC), the fixed
//!    per-round contribution, the group size, a hash commitment of a secret
//!    seed (`sha256(seed)`), and a round timeout in ledgers. The organizer is
//!    automatically the first member.
//! 2. Other members `join` (each signs for themselves) until the group is
//!    full; round 1 then starts. No money moves before the group is full.
//! 3. Every member `contribute`s exactly the fixed amount per round. Funds are
//!    held by this contract, never by a treasurer/organizer.
//! 4. Once everyone has contributed, anyone can call `draw(seed)`. The seed
//!    must match the commitment made at deploy time, so the organizer cannot
//!    change it after seeing contributions. The winner is picked
//!    deterministically from members who have not won yet:
//!    `sha256(seed || ledger_sequence || round) mod eligible_count`, recorded
//!    on-chain, and anyone can recompute it from public data. Then anyone
//!    calls `payout()` to transfer the whole pot to the recorded winner and
//!    start the next round. Draw and payout are separate calls on purpose:
//!    the winner depends on the execution ledger, so a combined call can pick
//!    a different winner at execution than at simulation time and trap on
//!    Soroban's transaction footprint (observed live on testnet). Recording
//!    the winner first makes the payout footprint deterministic. After
//!    `max_members` rounds everyone has received the pot exactly once and the
//!    group is finished.
//! 5. Safety valve: if a round is not completed (someone never contributes, or
//!    the seed is never revealed) within `round_timeout_ledgers`, anyone can
//!    call `refund_expired_round()` and every contribution of that round is
//!    returned. Funds can therefore never be locked in the contract forever;
//!    the round simply restarts.
//!
//! Known limitation (honest): the organizer knows the seed, so in theory they
//! could choose *when* to reveal it to bias which ledger sequence feeds the
//! hash. The commitment prevents changing the seed, and the timeout/refund
//! path bounds the damage, but a production version should use multi-party
//! commit–reveal (every member commits a share) or a VRF. See README.

#![no_std]

use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, token, Address, Bytes,
    BytesN, Env, Vec,
};

#[contractevent]
pub struct Created {
    #[topic]
    pub organizer: Address,
    pub max_members: u32,
}

#[contractevent]
pub struct Joined {
    #[topic]
    pub member: Address,
    pub member_count: u32,
}

#[contractevent]
pub struct Contributed {
    #[topic]
    pub member: Address,
    pub round: u32,
}

#[contractevent]
pub struct Drawn {
    #[topic]
    pub winner: Address,
    pub round: u32,
    pub ledger: u32,
}

#[contractevent]
pub struct Payout {
    #[topic]
    pub winner: Address,
    pub pot: i128,
    pub round: u32,
}

#[contractevent]
pub struct Refunded {
    pub members_refunded: u32,
    pub round: u32,
}

const MAX_MEMBERS: u32 = 50;
// ~29 days at ~5s/ledger; extended on every mutation so an active group
// never has its instance storage archived mid-cycle.
const TTL_THRESHOLD: u32 = 100_000;
const TTL_EXTEND_TO: u32 = 500_000;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    InvalidContribution = 1,
    InvalidGroupSize = 2,
    InvalidTimeout = 3,
    GroupFull = 4,
    AlreadyMember = 5,
    NotMember = 6,
    GroupNotActive = 7,
    AlreadyContributed = 8,
    NotAllContributed = 9,
    WrongSeed = 10,
    GroupFinished = 11,
    RoundNotExpired = 12,
    NothingToRefund = 13,
    AlreadyDrawn = 14,
    NoPendingPayout = 15,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Phase {
    Forming = 0,
    Active = 1,
    Finished = 2,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupInfo {
    pub organizer: Address,
    pub token: Address,
    pub contribution: i128,
    pub max_members: u32,
    pub member_count: u32,
    pub phase: Phase,
    pub round: u32,
    pub contributed_count: u32,
    pub pot: i128,
    pub round_start_ledger: u32,
    pub round_timeout_ledgers: u32,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Organizer,
    Token,
    Contribution,
    MaxMembers,
    SeedHash,
    RoundTimeout,
    Phase,
    Round,
    RoundStartLedger,
    Members,
    Won,
    Contributed,
    PendingWinner,
}

#[contract]
pub struct ArisanEscrow;

#[contractimpl]
impl ArisanEscrow {
    /// Create a group. `seed_hash` must be `sha256(seed)` for a secret seed
    /// of at least 16 bytes that the organizer reveals at each draw.
    pub fn __constructor(
        env: Env,
        organizer: Address,
        token: Address,
        contribution: i128,
        max_members: u32,
        seed_hash: BytesN<32>,
        round_timeout_ledgers: u32,
    ) -> Result<(), Error> {
        organizer.require_auth();
        if contribution <= 0 {
            return Err(Error::InvalidContribution);
        }
        if !(2..=MAX_MEMBERS).contains(&max_members) {
            return Err(Error::InvalidGroupSize);
        }
        if round_timeout_ledgers == 0 {
            return Err(Error::InvalidTimeout);
        }
        let s = env.storage().instance();
        s.set(&DataKey::Organizer, &organizer);
        s.set(&DataKey::Token, &token);
        s.set(&DataKey::Contribution, &contribution);
        s.set(&DataKey::MaxMembers, &max_members);
        s.set(&DataKey::SeedHash, &seed_hash);
        s.set(&DataKey::RoundTimeout, &round_timeout_ledgers);
        s.set(&DataKey::Phase, &Phase::Forming);
        s.set(&DataKey::Round, &0u32);
        s.set(&DataKey::RoundStartLedger, &env.ledger().sequence());
        let mut members = Vec::new(&env);
        members.push_back(organizer.clone());
        s.set(&DataKey::Members, &members);
        let mut won = Vec::new(&env);
        won.push_back(false);
        s.set(&DataKey::Won, &won);
        let mut contributed = Vec::new(&env);
        contributed.push_back(false);
        s.set(&DataKey::Contributed, &contributed);
        extend_ttl(&env);
        Created {
            organizer,
            max_members,
        }
        .publish(&env);
        Ok(())
    }

    /// Join the group. Each member signs for themselves; nobody can be added
    /// by someone else. When the last seat fills, round 1 starts.
    pub fn join(env: Env, member: Address) -> Result<(), Error> {
        member.require_auth();
        if load_phase(&env) == Phase::Finished {
            return Err(Error::GroupFinished);
        }
        let mut members = load_members(&env);
        if members.contains(&member) {
            return Err(Error::AlreadyMember);
        }
        if members.len() >= load_max_members(&env) {
            return Err(Error::GroupFull);
        }
        members.push_back(member.clone());
        let mut won = load_won(&env);
        won.push_back(false);
        let mut contributed = load_contributed(&env);
        contributed.push_back(false);
        let s = env.storage().instance();
        s.set(&DataKey::Members, &members);
        s.set(&DataKey::Won, &won);
        s.set(&DataKey::Contributed, &contributed);
        if members.len() == load_max_members(&env) {
            s.set(&DataKey::Phase, &Phase::Active);
            s.set(&DataKey::Round, &1u32);
            s.set(&DataKey::RoundStartLedger, &env.ledger().sequence());
        }
        extend_ttl(&env);
        Joined {
            member,
            member_count: members.len(),
        }
        .publish(&env);
        Ok(())
    }

    /// Contribute exactly the fixed amount for the current round.
    pub fn contribute(env: Env, member: Address) -> Result<(), Error> {
        member.require_auth();
        if load_phase(&env) != Phase::Active {
            return Err(Error::GroupNotActive);
        }
        if pending_winner(&env).is_some() {
            return Err(Error::AlreadyDrawn);
        }
        let members = load_members(&env);
        let idx = index_of(&members, &member).ok_or(Error::NotMember)?;
        let mut contributed = load_contributed(&env);
        if contributed.get(idx).unwrap_or(false) {
            return Err(Error::AlreadyContributed);
        }
        let amount = load_contribution(&env);
        token::Client::new(&env, &load_token(&env)).transfer(
            &member,
            &env.current_contract_address(),
            &amount,
        );
        contributed.set(idx, true);
        env.storage()
            .instance()
            .set(&DataKey::Contributed, &contributed);
        extend_ttl(&env);
        Contributed {
            member,
            round: load_round(&env),
        }
        .publish(&env);
        Ok(())
    }

    /// Reveal the seed and draw this round's winner from members who have not
    /// won yet. The winner is recorded on-chain; call `payout()` next to
    /// transfer the pot. Callable by anyone holding the seed (in practice the
    /// organizer reveals it; after the first reveal it is public, so later
    /// rounds can be triggered by anyone). Returns the winner.
    pub fn draw(env: Env, seed: Bytes) -> Result<Address, Error> {
        if load_phase(&env) == Phase::Finished {
            return Err(Error::GroupFinished);
        }
        if load_phase(&env) != Phase::Active {
            return Err(Error::GroupNotActive);
        }
        if pending_winner(&env).is_some() {
            return Err(Error::AlreadyDrawn);
        }
        let committed: BytesN<32> = env
            .storage()
            .instance()
            .get(&DataKey::SeedHash)
            .unwrap();
        if env.crypto().sha256(&seed).to_bytes() != committed {
            return Err(Error::WrongSeed);
        }
        let contributed = load_contributed(&env);
        if contributed.iter().any(|c| !c) {
            return Err(Error::NotAllContributed);
        }
        let members = load_members(&env);
        let won = load_won(&env);
        // Eligible = has not won yet.
        let mut eligible: Vec<u32> = Vec::new(&env);
        for i in 0..members.len() {
            if !won.get(i).unwrap_or(false) {
                eligible.push_back(i);
            }
        }
        // Deterministic, publicly recomputable draw.
        let mut material = seed.clone();
        material.append(&Bytes::from_slice(
            &env,
            &env.ledger().sequence().to_be_bytes(),
        ));
        material.append(&Bytes::from_slice(&env, &load_round(&env).to_be_bytes()));
        let digest = env.crypto().sha256(&material).to_bytes().to_array();
        let mut n: u64 = 0;
        for b in digest.iter().take(8) {
            n = (n << 8) | (*b as u64);
        }
        let pick = (n % eligible.len() as u64) as u32;
        let winner = members.get(eligible.get(pick).unwrap()).unwrap();
        env.storage()
            .instance()
            .set(&DataKey::PendingWinner, &winner);
        extend_ttl(&env);
        Drawn {
            winner: winner.clone(),
            round: load_round(&env),
            ledger: env.ledger().sequence(),
        }
        .publish(&env);
        Ok(winner)
    }

    /// Transfer the pot to the winner recorded by `draw()` and advance to the
    /// next round (or finish the group). Callable by anyone; the recipient
    /// and amount are fixed by contract state, so the caller cannot divert
    /// funds. Returns the winner.
    pub fn payout(env: Env) -> Result<Address, Error> {
        let winner = pending_winner(&env).ok_or(Error::NoPendingPayout)?;
        let members = load_members(&env);
        let winner_idx = index_of(&members, &winner).unwrap();
        let pot = load_contribution(&env) * members.len() as i128;
        token::Client::new(&env, &load_token(&env)).transfer(
            &env.current_contract_address(),
            &winner,
            &pot,
        );
        let payout_round = load_round(&env);
        let mut won = load_won(&env);
        won.set(winner_idx, true);
        let s = env.storage().instance();
        s.set(&DataKey::Won, &won);
        s.remove(&DataKey::PendingWinner);
        if won.iter().all(|w| w) {
            s.set(&DataKey::Phase, &Phase::Finished);
        } else {
            s.set(&DataKey::Round, &(payout_round + 1));
            s.set(&DataKey::RoundStartLedger, &env.ledger().sequence());
            let mut reset = Vec::new(&env);
            for _ in 0..members.len() {
                reset.push_back(false);
            }
            s.set(&DataKey::Contributed, &reset);
        }
        extend_ttl(&env);
        Payout {
            winner: winner.clone(),
            pot,
            round: payout_round,
        }
        .publish(&env);
        Ok(winner)
    }

    /// If the current round exceeded its timeout (missing contributions or
    /// the seed was never revealed), return this round's contributions to
    /// whoever paid and restart the round. Callable by anyone.
    pub fn refund_expired_round(env: Env) -> Result<u32, Error> {
        if load_phase(&env) != Phase::Active {
            return Err(Error::GroupNotActive);
        }
                if pending_winner(&env).is_some() {
            // Winner already drawn; the pot is theirs, not refundable.
            return Err(Error::AlreadyDrawn);
        }
let start: u32 = env
            .storage()
            .instance()
            .get(&DataKey::RoundStartLedger)
            .unwrap();
        let timeout: u32 = env
            .storage()
            .instance()
            .get(&DataKey::RoundTimeout)
            .unwrap();
        if env.ledger().sequence() <= start + timeout {
            return Err(Error::RoundNotExpired);
        }
        let members = load_members(&env);
        let contributed = load_contributed(&env);
        let amount = load_contribution(&env);
        let token_client = token::Client::new(&env, &load_token(&env));
        let mut refunded: u32 = 0;
        for i in 0..members.len() {
            if contributed.get(i).unwrap_or(false) {
                token_client.transfer(
                    &env.current_contract_address(),
                    &members.get(i).unwrap(),
                    &amount,
                );
                refunded += 1;
            }
        }
        if refunded == 0 {
            return Err(Error::NothingToRefund);
        }
        let mut reset = Vec::new(&env);
        for _ in 0..members.len() {
            reset.push_back(false);
        }
        let s = env.storage().instance();
        s.set(&DataKey::Contributed, &reset);
        s.set(&DataKey::RoundStartLedger, &env.ledger().sequence());
        extend_ttl(&env);
        Refunded {
            members_refunded: refunded,
            round: load_round(&env),
        }
        .publish(&env);
        Ok(refunded)
    }

    // ---- Views ----

    pub fn group_info(env: Env) -> GroupInfo {
        let s = env.storage().instance();
        let members = load_members(&env);
        let contributed = load_contributed(&env);
        GroupInfo {
            organizer: s.get(&DataKey::Organizer).unwrap(),
            token: load_token(&env),
            contribution: load_contribution(&env),
            max_members: load_max_members(&env),
            member_count: members.len(),
            phase: load_phase(&env),
            round: load_round(&env),
            contributed_count: contributed.iter().filter(|c| *c).count() as u32,
            pot: load_contribution(&env) * members.len() as i128,
            round_start_ledger: s.get(&DataKey::RoundStartLedger).unwrap(),
            round_timeout_ledgers: s.get(&DataKey::RoundTimeout).unwrap(),
        }
    }

    pub fn members(env: Env) -> Vec<Address> {
        load_members(&env)
    }

    pub fn has_won(env: Env, member: Address) -> bool {
        match index_of(&load_members(&env), &member) {
            Some(i) => load_won(&env).get(i).unwrap_or(false),
            None => false,
        }
    }

    pub fn has_contributed(env: Env, member: Address) -> bool {
        match index_of(&load_members(&env), &member) {
            Some(i) => load_contributed(&env).get(i).unwrap_or(false),
            None => false,
        }
    }

    /// Winner drawn for the current round, awaiting `payout()` (if any).
    pub fn pending_winner(env: Env) -> Option<Address> {
        pending_winner(&env)
    }

    pub fn version(_env: Env) -> u32 {
        1
    }
}

fn pending_winner(env: &Env) -> Option<Address> {
    env.storage().instance().get(&DataKey::PendingWinner)
}

fn extend_ttl(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);
}

fn load_phase(env: &Env) -> Phase {
    env.storage().instance().get(&DataKey::Phase).unwrap()
}
fn load_round(env: &Env) -> u32 {
    env.storage().instance().get(&DataKey::Round).unwrap()
}
fn load_token(env: &Env) -> Address {
    env.storage().instance().get(&DataKey::Token).unwrap()
}
fn load_contribution(env: &Env) -> i128 {
    env.storage()
        .instance()
        .get(&DataKey::Contribution)
        .unwrap()
}
fn load_max_members(env: &Env) -> u32 {
    env.storage().instance().get(&DataKey::MaxMembers).unwrap()
}
fn load_members(env: &Env) -> Vec<Address> {
    env.storage().instance().get(&DataKey::Members).unwrap()
}
fn load_won(env: &Env) -> Vec<bool> {
    env.storage().instance().get(&DataKey::Won).unwrap()
}
fn load_contributed(env: &Env) -> Vec<bool> {
    env.storage()
        .instance()
        .get(&DataKey::Contributed)
        .unwrap()
}
fn index_of(members: &Vec<Address>, who: &Address) -> Option<u32> {
    for i in 0..members.len() {
        if members.get(i).as_ref() == Some(who) {
            return Some(i);
        }
    }
    None
}

#[cfg(test)]
mod test;
