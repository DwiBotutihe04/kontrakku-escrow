//! KontrakKu — proof-of-delivery escrow for freelancers, on Stellar (Soroban).
//!
//! A client locks milestone funds in this contract. The freelancer submits a
//! hash of the deliverable (proof of delivery). Funds move only through one
//! of four paths: client approval, silence timeout, arbiter dispute
//! resolution, or refund when no proof ever arrived. Escrow state is fully
//! readable on-chain (`get` / `count`), so a payment agent can verify
//! "proof submitted, not yet approved" before releasing anything off-chain.

#![no_std]

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, panic_with_error, symbol_short, token,
    Address, BytesN, Env, String,
};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotFound = 1,
    InvalidAmount = 2,
    InvalidDeadline = 3,
    SameParty = 4,
    WrongState = 5,
    TooEarly = 6,
    TooLate = 7,
    NotParty = 8,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Status {
    Created = 0,
    Funded = 1,
    ProofSubmitted = 2,
    Disputed = 3,
    Released = 4,
    Refunded = 5,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Escrow {
    pub client: Address,
    pub freelancer: Address,
    pub arbiter: Address,
    pub token: Address,
    pub amount: i128,
    pub deadline: u64,
    /// Seconds the client has to approve/dispute after proof is submitted
    /// before the freelancer may claim by timeout.
    pub review_window: u64,
    pub title: String,
    pub status: Status,
    pub proof_hash: Option<BytesN<32>>,
    pub proof_uri: Option<String>,
    pub proof_at: u64,
}

#[contracttype]
pub enum DataKey {
    Counter,
    Escrow(u64),
}

#[contract]
pub struct KontrakKu;

#[contractimpl]
impl KontrakKu {
    /// Create an escrow agreement. Funds are not moved yet; call `fund`.
    pub fn create(
        env: Env,
        client: Address,
        freelancer: Address,
        arbiter: Address,
        token: Address,
        amount: i128,
        deadline: u64,
        review_window: u64,
        title: String,
    ) -> u64 {
        client.require_auth();
        if amount <= 0 {
            panic_with_error!(&env, Error::InvalidAmount);
        }
        if deadline <= env.ledger().timestamp() {
            panic_with_error!(&env, Error::InvalidDeadline);
        }
        if client == freelancer || arbiter == client || arbiter == freelancer {
            panic_with_error!(&env, Error::SameParty);
        }
        let id: u64 = env.storage().instance().get(&DataKey::Counter).unwrap_or(0);
        let escrow = Escrow {
            client,
            freelancer,
            arbiter,
            token,
            amount,
            deadline,
            review_window,
            title,
            status: Status::Created,
            proof_hash: None,
            proof_uri: None,
            proof_at: 0,
        };
        env.storage().persistent().set(&DataKey::Escrow(id), &escrow);
        env.storage().instance().set(&DataKey::Counter, &(id + 1));
        env.events()
            .publish((symbol_short!("create"), id), escrow.amount);
        id
    }

    /// Client locks the milestone funds into the contract.
    pub fn fund(env: Env, id: u64) {
        let mut e = Self::load(&env, id);
        e.client.require_auth();
        Self::expect(&env, &e, Status::Created);
        token::Client::new(&env, &e.token).transfer(
            &e.client,
            &env.current_contract_address(),
            &e.amount,
        );
        e.status = Status::Funded;
        Self::save(&env, id, &e);
        env.events().publish((symbol_short!("fund"), id), e.amount);
    }

    /// Freelancer submits proof of delivery: SHA-256 hash of the deliverable
    /// plus a URI where the client can fetch it. The hash binds the exact
    /// bytes delivered; swapping the file afterwards is detectable.
    pub fn submit_proof(env: Env, id: u64, proof_hash: BytesN<32>, proof_uri: String) {
        let mut e = Self::load(&env, id);
        e.freelancer.require_auth();
        Self::expect(&env, &e, Status::Funded);
        if env.ledger().timestamp() > e.deadline {
            panic_with_error!(&env, Error::TooLate);
        }
        e.proof_hash = Some(proof_hash);
        e.proof_uri = Some(proof_uri);
        e.proof_at = env.ledger().timestamp();
        e.status = Status::ProofSubmitted;
        Self::save(&env, id, &e);
        env.events().publish((symbol_short!("proof"), id), e.proof_at);
    }

    /// Client approves the delivered work; funds release to the freelancer.
    pub fn approve(env: Env, id: u64) {
        let mut e = Self::load(&env, id);
        e.client.require_auth();
        Self::expect(&env, &e, Status::ProofSubmitted);
        Self::pay(&env, &e, &e.freelancer.clone());
        e.status = Status::Released;
        Self::save(&env, id, &e);
        env.events()
            .publish((symbol_short!("release"), id), e.amount);
    }

    /// Client stayed silent for the whole review window after proof:
    /// the freelancer claims the funds. Protects freelancers from
    /// "delivered but never paid" without needing the arbiter.
    pub fn claim_timeout(env: Env, id: u64) {
        let mut e = Self::load(&env, id);
        e.freelancer.require_auth();
        Self::expect(&env, &e, Status::ProofSubmitted);
        if env.ledger().timestamp() < e.proof_at.saturating_add(e.review_window) {
            panic_with_error!(&env, Error::TooEarly);
        }
        Self::pay(&env, &e, &e.freelancer.clone());
        e.status = Status::Released;
        Self::save(&env, id, &e);
        env.events()
            .publish((symbol_short!("timeout"), id), e.amount);
    }

    /// Either party freezes the escrow. While disputed, no release,
    /// timeout claim, or refund can move the funds.
    pub fn dispute(env: Env, id: u64, caller: Address) {
        let mut e = Self::load(&env, id);
        caller.require_auth();
        if caller != e.client && caller != e.freelancer {
            panic_with_error!(&env, Error::NotParty);
        }
        if e.status != Status::Funded && e.status != Status::ProofSubmitted {
            panic_with_error!(&env, Error::WrongState);
        }
        e.status = Status::Disputed;
        Self::save(&env, id, &e);
        env.events().publish((symbol_short!("dispute"), id), caller);
    }

    /// Arbiter decides a dispute: release to freelancer or refund client.
    pub fn resolve(env: Env, id: u64, release_to_freelancer: bool) {
        let mut e = Self::load(&env, id);
        e.arbiter.require_auth();
        Self::expect(&env, &e, Status::Disputed);
        if release_to_freelancer {
            Self::pay(&env, &e, &e.freelancer.clone());
            e.status = Status::Released;
        } else {
            Self::pay(&env, &e, &e.client.clone());
            e.status = Status::Refunded;
        }
        Self::save(&env, id, &e);
        env.events()
            .publish((symbol_short!("resolve"), id), release_to_freelancer);
    }

    /// No proof arrived by the deadline: client takes the funds back.
    pub fn refund(env: Env, id: u64) {
        let mut e = Self::load(&env, id);
        e.client.require_auth();
        Self::expect(&env, &e, Status::Funded);
        if env.ledger().timestamp() <= e.deadline {
            panic_with_error!(&env, Error::TooEarly);
        }
        Self::pay(&env, &e, &e.client.clone());
        e.status = Status::Refunded;
        Self::save(&env, id, &e);
        env.events()
            .publish((symbol_short!("refund"), id), e.amount);
    }

    /// Agent-readable escrow state.
    pub fn get(env: Env, id: u64) -> Escrow {
        Self::load(&env, id)
    }

    pub fn count(env: Env) -> u64 {
        env.storage().instance().get(&DataKey::Counter).unwrap_or(0)
    }

    fn load(env: &Env, id: u64) -> Escrow {
        match env.storage().persistent().get(&DataKey::Escrow(id)) {
            Some(e) => e,
            None => panic_with_error!(env, Error::NotFound),
        }
    }

    fn save(env: &Env, id: u64, e: &Escrow) {
        env.storage().persistent().set(&DataKey::Escrow(id), e);
    }

    fn expect(env: &Env, e: &Escrow, want: Status) {
        if e.status != want {
            panic_with_error!(env, Error::WrongState);
        }
    }

    fn pay(env: &Env, e: &Escrow, to: &Address) {
        token::Client::new(env, &e.token).transfer(
            &env.current_contract_address(),
            to,
            &e.amount,
        );
    }
}

#[cfg(test)]
mod test;
