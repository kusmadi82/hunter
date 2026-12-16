use super::*;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{token, Address, Bytes, Env};

const CONTRIBUTION: i128 = 100;
const SEED: &[u8] = b"arisan-demo-seed-0123456789abcdef";

struct Setup {
    env: Env,
    client: ArisanEscrowClient<'static>,
    token_client: token::Client<'static>,
    organizer: Address,
    members: Vec<Address>,
}

fn setup(max_members: u32, timeout: u32) -> Setup {
    let env = Env::default();
    env.mock_all_auths();
    let organizer = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let token_id = env
        .register_stellar_asset_contract_v2(token_admin.clone())
        .address();
    let seed_hash = env
        .crypto()
        .sha256(&Bytes::from_slice(&env, SEED))
        .to_bytes();
    let contract_id = env.register(
        ArisanEscrow,
        (
            organizer.clone(),
            token_id.clone(),
            CONTRIBUTION,
            max_members,
            seed_hash,
            timeout,
        ),
    );
    let client = ArisanEscrowClient::new(&env, &contract_id);
    let token_client = token::Client::new(&env, &token_id);
    let asset_client = token::StellarAssetClient::new(&env, &token_id);
    let mut members = Vec::new(&env);
    members.push_back(organizer.clone());
    for _ in 1..max_members {
        members.push_back(Address::generate(&env));
    }
    for m in members.iter() {
        asset_client.mint(&m, &10_000);
    }
    Setup {
        env,
        client,
        token_client,
        organizer,
        members,
    }
}

fn join_all(s: &Setup) {
    for m in s.members.iter().skip(1) {
        s.client.join(&m);
    }
}

fn draw_and_pay(s: &Setup) -> Address {
    let winner = s.client.draw(&Bytes::from_slice(&s.env, SEED));
    assert_eq!(s.client.pending_winner(), Some(winner.clone()));
    assert_eq!(s.client.payout(), winner);
    assert_eq!(s.client.pending_winner(), None);
    winner
}

fn contribute_all(s: &Setup) {
    for m in s.members.iter() {
        s.client.contribute(&m);
    }
}

#[test]
fn full_cycle_everyone_wins_exactly_once_and_nets_zero() {
    let s = setup(3, 100_000);
    join_all(&s);
    let info = s.client.group_info();
    assert_eq!(info.phase, Phase::Active);
    assert_eq!(info.round, 1);
    assert_eq!(info.pot, 300);

    let mut winners = Vec::new(&s.env);
    for _round in 0..3 {
        contribute_all(&s);
        // Advance the ledger so each round's draw material differs.
        s.env.ledger().with_mut(|li| li.sequence_number += 7);
        let winner = draw_and_pay(&s);
        assert!(!winners.contains(&winner), "winner must not repeat");
        winners.push_back(winner);
    }
    assert_eq!(winners.len(), 3);
    assert_eq!(s.client.group_info().phase, Phase::Finished);
    // Everyone paid 3x100 and received 300 once: net zero, escrow empty.
    for m in s.members.iter() {
        assert_eq!(s.token_client.balance(&m), 10_000);
        assert!(s.client.has_won(&m));
    }
    assert_eq!(s.token_client.balance(&s.client.address), 0);
}

#[test]
fn pot_goes_to_winner_in_full() {
    let s = setup(4, 100_000);
    join_all(&s);
    contribute_all(&s);
    assert_eq!(s.token_client.balance(&s.client.address), 400);
    let before: Vec<i128> = {
        let mut v = Vec::new(&s.env);
        for m in s.members.iter() {
            v.push_back(s.token_client.balance(&m));
        }
        v
    };
    let winner = draw_and_pay(&s);
    for (i, m) in s.members.iter().enumerate() {
        let expected = if m == winner {
            before.get(i as u32).unwrap() + 400
        } else {
            before.get(i as u32).unwrap()
        };
        assert_eq!(s.token_client.balance(&m), expected);
    }
    assert_eq!(s.token_client.balance(&s.client.address), 0);
    assert_eq!(s.client.group_info().round, 2);
}

#[test]
fn join_rejects_duplicate_and_overflow() {
    let s = setup(2, 100_000);
    assert_eq!(
        s.client.try_join(&s.organizer),
        Err(Ok(Error::AlreadyMember))
    );
    let second = s.members.get(1).unwrap();
    s.client.join(&second);
    let third = Address::generate(&s.env);
    assert_eq!(s.client.try_join(&third), Err(Ok(Error::GroupFull)));
}

#[test]
fn contribute_requires_active_group_member_and_once_per_round() {
    let s = setup(3, 100_000);
    // Group not full yet.
    assert_eq!(
        s.client.try_contribute(&s.organizer),
        Err(Ok(Error::GroupNotActive))
    );
    join_all(&s);
    // Non-member cannot contribute.
    let outsider = Address::generate(&s.env);
    assert_eq!(
        s.client.try_contribute(&outsider),
        Err(Ok(Error::NotMember))
    );
    s.client.contribute(&s.organizer);
    assert!(s.client.has_contributed(&s.organizer));
    assert_eq!(
        s.client.try_contribute(&s.organizer),
        Err(Ok(Error::AlreadyContributed))
    );
}

#[test]
fn draw_requires_all_contributions_and_correct_seed() {
    let s = setup(3, 100_000);
    join_all(&s);
    s.client.contribute(&s.organizer);
    assert_eq!(
        s.client.try_draw(&Bytes::from_slice(&s.env, SEED)),
        Err(Ok(Error::NotAllContributed))
    );
    for m in s.members.iter().skip(1) {
        s.client.contribute(&m);
    }
    assert_eq!(
        s.client
            .try_draw(&Bytes::from_slice(&s.env, b"wrong-seed-wrong-seed-123456")),
        Err(Ok(Error::WrongSeed))
    );
    // Correct seed still works after failed attempts; funds untouched.
    assert_eq!(s.token_client.balance(&s.client.address), 300);
    let _winner = draw_and_pay(&s);
    assert_eq!(s.token_client.balance(&s.client.address), 0);
}

#[test]
fn refund_expired_round_returns_contributions() {
    let s = setup(3, 10);
    join_all(&s);
    s.client.contribute(&s.organizer);
    let second = s.members.get(1).unwrap();
    s.client.contribute(&second);
    // Not expired yet.
    assert_eq!(
        s.client.try_refund_expired_round(),
        Err(Ok(Error::RoundNotExpired))
    );
    s.env.ledger().with_mut(|li| li.sequence_number += 11);
    let refunded = s.client.refund_expired_round();
    assert_eq!(refunded, 2);
    assert_eq!(s.token_client.balance(&s.organizer), 10_000);
    assert_eq!(s.token_client.balance(&second), 10_000);
    assert_eq!(s.token_client.balance(&s.client.address), 0);
    assert!(!s.client.has_contributed(&s.organizer));
    // Round restarted: everyone can contribute again and finish the round.
    contribute_all(&s);
    let _winner = draw_and_pay(&s);
}

#[test]
fn finished_group_rejects_further_actions() {
    let s = setup(2, 100_000);
    join_all(&s);
    for _ in 0..2 {
        contribute_all(&s);
        s.env.ledger().with_mut(|li| li.sequence_number += 3);
        draw_and_pay(&s);
    }
    assert_eq!(s.client.group_info().phase, Phase::Finished);
    assert_eq!(
        s.client.try_draw(&Bytes::from_slice(&s.env, SEED)),
        Err(Ok(Error::GroupFinished))
    );
    assert_eq!(
        s.client.try_contribute(&s.organizer),
        Err(Ok(Error::GroupNotActive))
    );
}

#[test]
#[should_panic]
fn constructor_rejects_zero_contribution() {
    let env = Env::default();
    env.mock_all_auths();
    let organizer = Address::generate(&env);
    let token_id = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    let seed_hash = env
        .crypto()
        .sha256(&Bytes::from_slice(&env, SEED))
        .to_bytes();
    env.register(
        ArisanEscrow,
        (organizer, token_id, 0i128, 3u32, seed_hash, 100u32),
    );
}

#[test]
#[should_panic]
fn constructor_rejects_single_member_group() {
    let env = Env::default();
    env.mock_all_auths();
    let organizer = Address::generate(&env);
    let token_id = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    let seed_hash = env
        .crypto()
        .sha256(&Bytes::from_slice(&env, SEED))
        .to_bytes();
    env.register(
        ArisanEscrow,
        (organizer, token_id, CONTRIBUTION, 1u32, seed_hash, 100u32),
    );
}

#[test]
fn draw_records_winner_before_payout_and_blocks_refund() {
    let s = setup(3, 10);
    join_all(&s);
    // Payout with nothing drawn.
    assert_eq!(s.client.try_payout(), Err(Ok(Error::NoPendingPayout)));
    contribute_all(&s);
    let winner = s.client.draw(&Bytes::from_slice(&s.env, SEED));
    // Second draw and late refund are both rejected once drawn.
    assert_eq!(
        s.client.try_draw(&Bytes::from_slice(&s.env, SEED)),
        Err(Ok(Error::AlreadyDrawn))
    );
    s.env.ledger().with_mut(|li| li.sequence_number += 11);
    assert_eq!(
        s.client.try_refund_expired_round(),
        Err(Ok(Error::AlreadyDrawn))
    );
    // Pot still in escrow until payout, then goes to the recorded winner.
    assert_eq!(s.token_client.balance(&s.client.address), 300);
    assert_eq!(s.client.payout(), winner);
    assert_eq!(s.token_client.balance(&s.client.address), 0);
}
