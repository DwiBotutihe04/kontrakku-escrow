use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token, Address, BytesN, Env, String,
};

struct Fixture {
    env: Env,
    client: Address,
    freelancer: Address,
    arbiter: Address,
    token: Address,
    contract: KontrakKuClient<'static>,
}

fn setup() -> Fixture {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|li| li.timestamp = 1_000);
    let client = Address::generate(&env);
    let freelancer = Address::generate(&env);
    let arbiter = Address::generate(&env);
    let admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(admin.clone());
    let token = sac.address();
    token::StellarAssetClient::new(&env, &token).mint(&client, &10_000);
    let contract_id = env.register(KontrakKu, ());
    let contract = KontrakKuClient::new(&env, &contract_id);
    Fixture { env, client, freelancer, arbiter, token, contract }
}

fn funded(f: &Fixture) -> u64 {
    let id = f.contract.create(
        &f.client,
        &f.freelancer,
        &f.arbiter,
        &f.token,
        &1_000,
        &2_000,
        &500,
        &String::from_str(&f.env, "Logo design milestone"),
    );
    f.contract.fund(&id);
    id
}

fn proof(f: &Fixture, id: u64) {
    f.contract.submit_proof(
        &id,
        &BytesN::from_array(&f.env, &[7u8; 32]),
        &String::from_str(&f.env, "ipfs://deliverable-v1"),
    );
}

fn balance(f: &Fixture, who: &Address) -> i128 {
    token::Client::new(&f.env, &f.token).balance(who)
}

#[test]
fn happy_path_create_fund_proof_approve() {
    let f = setup();
    let id = funded(&f);
    assert_eq!(balance(&f, &f.client), 9_000);
    proof(&f, id);
    let e = f.contract.get(&id);
    assert_eq!(e.status, Status::ProofSubmitted);
    assert_eq!(e.proof_at, 1_000);
    f.contract.approve(&id);
    assert_eq!(balance(&f, &f.freelancer), 1_000);
    assert_eq!(f.contract.get(&id).status, Status::Released);
    assert_eq!(f.contract.count(), 1);
}

#[test]
fn approve_before_proof_rejected() {
    let f = setup();
    let id = funded(&f);
    assert!(f.contract.try_approve(&id).is_err());
    assert_eq!(balance(&f, &f.freelancer), 0);
}

#[test]
fn timeout_claim_too_early_rejected_then_succeeds() {
    let f = setup();
    let id = funded(&f);
    proof(&f, id);
    assert!(f.contract.try_claim_timeout(&id).is_err());
    f.env.ledger().with_mut(|li| li.timestamp = 1_500);
    f.contract.claim_timeout(&id);
    assert_eq!(balance(&f, &f.freelancer), 1_000);
    assert_eq!(f.contract.get(&id).status, Status::Released);
}

#[test]
fn dispute_freezes_release_and_arbiter_releases() {
    let f = setup();
    let id = funded(&f);
    proof(&f, id);
    f.contract.dispute(&id, &f.client);
    assert!(f.contract.try_approve(&id).is_err());
    f.env.ledger().with_mut(|li| li.timestamp = 9_999);
    assert!(f.contract.try_claim_timeout(&id).is_err());
    f.contract.resolve(&id, &true);
    assert_eq!(balance(&f, &f.freelancer), 1_000);
    assert_eq!(f.contract.get(&id).status, Status::Released);
}

#[test]
fn arbiter_can_refund_client() {
    let f = setup();
    let id = funded(&f);
    proof(&f, id);
    f.contract.dispute(&id, &f.freelancer);
    f.contract.resolve(&id, &false);
    assert_eq!(balance(&f, &f.client), 10_000);
    assert_eq!(balance(&f, &f.freelancer), 0);
    assert_eq!(f.contract.get(&id).status, Status::Refunded);
}

#[test]
fn refund_without_proof_after_deadline_only() {
    let f = setup();
    let id = funded(&f);
    assert!(f.contract.try_refund(&id).is_err());
    f.env.ledger().with_mut(|li| li.timestamp = 2_001);
    f.contract.refund(&id);
    assert_eq!(balance(&f, &f.client), 10_000);
    assert_eq!(f.contract.get(&id).status, Status::Refunded);
}

#[test]
fn proof_after_deadline_rejected() {
    let f = setup();
    let id = funded(&f);
    f.env.ledger().with_mut(|li| li.timestamp = 2_001);
    assert!(f
        .contract
        .try_submit_proof(
            &id,
            &BytesN::from_array(&f.env, &[1u8; 32]),
            &String::from_str(&f.env, "ipfs://late"),
        )
        .is_err());
}

#[test]
fn invalid_create_rejected() {
    let f = setup();
    // zero amount
    assert!(f
        .contract
        .try_create(
            &f.client, &f.freelancer, &f.arbiter, &f.token, &0, &2_000, &500,
            &String::from_str(&f.env, "x"),
        )
        .is_err());
    // client == freelancer
    assert!(f
        .contract
        .try_create(
            &f.client, &f.client, &f.arbiter, &f.token, &100, &2_000, &500,
            &String::from_str(&f.env, "x"),
        )
        .is_err());
    // past deadline
    assert!(f
        .contract
        .try_create(
            &f.client, &f.freelancer, &f.arbiter, &f.token, &100, &999, &500,
            &String::from_str(&f.env, "x"),
        )
        .is_err());
}

#[test]
fn double_release_rejected() {
    let f = setup();
    let id = funded(&f);
    proof(&f, id);
    f.contract.approve(&id);
    assert!(f.contract.try_approve(&id).is_err());
    assert!(f.contract.try_claim_timeout(&id).is_err());
    assert_eq!(balance(&f, &f.freelancer), 1_000);
}
