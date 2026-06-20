#![no_std]
use soroban_sdk::{contract, contractimpl, contracttype, Address, BytesN, Env, String, Symbol};

/// Counters for issuing sequential project and REC token ids.
const NEXT_PROJECT_ID: Symbol = soroban_sdk::symbol_short!("NEXT_PID");
const NEXT_TOKEN_ID: Symbol = soroban_sdk::symbol_short!("NEXT_TID");

/// Lifecycle status of a registered solar project.
/// Mirrors the "Project Registry Contract" responsibility in the design doc.
#[contracttype]
#[derive(Clone, PartialEq, Eq)]
pub enum ProjectStatus {
    Pending,
    Approved,
    Rejected,
}

/// A registered solar project (producer identity + technical metadata).
#[contracttype]
#[derive(Clone)]
pub struct Project {
    pub producer: Address,
    pub location: String,
    pub technology: String,
    pub capacity_kw: u32,
    pub meter_hash: BytesN<32>,
    pub status: ProjectStatus,
}

/// A single monthly MRV (measurement, reporting, verification) submission.
/// mwh_centi stores MWh * 100 so we can represent e.g. 2.40 MWh as 240
/// without floating point in a no_std contract.
#[contracttype]
#[derive(Clone)]
pub struct Reading {
    pub mwh_centi: u32,
    pub data_hash: BytesN<32>,
    pub verified: bool,
}

/// Metadata for a minted REC-backed asset. 1 REC = 1 MWh of verified
/// generation, per the platform's basic rule.
#[contracttype]
#[derive(Clone)]
pub struct RecMetadata {
    pub project_id: u64,
    pub quantity: u32,
    pub vintage: Symbol,
    pub country: String,
    pub technology: String,
    pub verification_hash: BytesN<32>,
    pub owner: Address,
    pub retired: bool,
}

/// On-chain proof that a REC was retired by a specific buyer, tying the
/// retirement back to the originating producer for the certificate.
#[contracttype]
#[derive(Clone)]
pub struct RetirementRecord {
    pub buyer: Address,
    pub producer: Address,
    pub quantity: u32,
    pub vintage: Symbol,
    pub retire_date: u64,
    pub cert_hash: BytesN<32>,
}

#[contracttype]
pub enum DataKey {
    Project(u64),
    Reading(u64, Symbol), // (project_id, reporting period)
    Rec(u64),
    Retirement(u64),
}

#[contract]
pub struct Kaban;

#[contractimpl]
impl Kaban {
    /// Producer onboarding: registers a new solar project as Pending.
    /// Maps to the Project Registry Contract's `register_project`.
    pub fn register_project(
        env: Env,
        producer: Address,
        location: String,
        technology: String,
        capacity_kw: u32,
        meter_hash: BytesN<32>,
    ) -> u64 {
        producer.require_auth();
        assert!(capacity_kw > 0, "capacity must be positive");

        let project_id: u64 = env.storage().instance().get(&NEXT_PROJECT_ID).unwrap_or(0);
        env.storage()
            .instance()
            .set(&NEXT_PROJECT_ID, &(project_id + 1));

        let project = Project {
            producer,
            location,
            technology,
            capacity_kw,
            meter_hash,
            status: ProjectStatus::Pending,
        };
        env.storage()
            .persistent()
            .set(&DataKey::Project(project_id), &project);

        project_id
    }

    /// Platform/admin approves a pending project, allowing it to submit
    /// readings. Maps to `approve_project`.
    pub fn approve_project(env: Env, admin: Address, project_id: u64) {
        admin.require_auth();

        let key = DataKey::Project(project_id);
        let mut project: Project = env.storage().persistent().get(&key).expect("project not found");
        project.status = ProjectStatus::Approved;
        env.storage().persistent().set(&key, &project);
    }

    /// MRV data submission: producer reports generation for one period.
    /// Stores the data hash on-chain for auditability and runs a basic
    /// plausibility check against the project's rated capacity.
    /// Maps to the MRV Verification Contract's `submit_reading`.
    pub fn submit_reading(
        env: Env,
        producer: Address,
        project_id: u64,
        period: Symbol,
        mwh_centi: u32,
        data_hash: BytesN<32>,
    ) {
        producer.require_auth();

        let project_key = DataKey::Project(project_id);
        let project: Project = env
            .storage()
            .persistent()
            .get(&project_key)
            .expect("project not found");
        assert_eq!(project.producer, producer, "caller is not the project producer");
        assert_eq!(project.status, ProjectStatus::Approved, "project not approved");

        let reading_key = DataKey::Reading(project_id, period.clone());
        assert!(
            !env.storage().persistent().has(&reading_key),
            "reading already submitted for this period"
        );

        // Plausibility guard: cap at a generous 31-day, 100% capacity-factor
        // ceiling (744 hours) so obviously bogus readings are rejected early.
        let max_mwh_centi: u64 = (project.capacity_kw as u64) * 744 / 10;
        assert!(
            (mwh_centi as u64) <= max_mwh_centi,
            "submitted generation implausible for site capacity"
        );

        let reading = Reading {
            mwh_centi,
            data_hash,
            verified: false,
        };
        env.storage().persistent().set(&reading_key, &reading);
    }

    /// Oracle verification + REC minting in one signed step: the oracle
    /// confirms the reading is valid, then the contract mints a REC-backed
    /// asset for the verified MWh. Maps to `mark_verified` + `mint_rec`.
    pub fn verify_and_mint(
        env: Env,
        oracle: Address,
        project_id: u64,
        period: Symbol,
        country: String,
    ) -> u64 {
        oracle.require_auth();

        let project_key = DataKey::Project(project_id);
        let project: Project = env
            .storage()
            .persistent()
            .get(&project_key)
            .expect("project not found");

        let reading_key = DataKey::Reading(project_id, period.clone());
        let mut reading: Reading = env
            .storage()
            .persistent()
            .get(&reading_key)
            .expect("reading not found");
        assert!(!reading.verified, "reading already verified");

        reading.verified = true;
        env.storage().persistent().set(&reading_key, &reading);

        // 1 REC = 1 MWh of verified generation (floor to whole units).
        let quantity = reading.mwh_centi / 100;
        assert!(quantity > 0, "verified generation below 1 MWh, cannot mint a REC");

        let token_id: u64 = env.storage().instance().get(&NEXT_TOKEN_ID).unwrap_or(0);
        env.storage().instance().set(&NEXT_TOKEN_ID, &(token_id + 1));

        let rec = RecMetadata {
            project_id,
            quantity,
            vintage: period,
            country,
            technology: project.technology.clone(),
            verification_hash: reading.data_hash.clone(),
            owner: project.producer.clone(),
            retired: false,
        };
        env.storage().persistent().set(&DataKey::Rec(token_id), &rec);

        token_id
    }

    /// Marketplace purchase: transfers ownership of a REC-backed asset from
    /// a producer (or reseller) to a buyer. Maps to `transfer_rec`.
    pub fn transfer_rec(env: Env, token_id: u64, from: Address, to: Address) {
        from.require_auth();

        let key = DataKey::Rec(token_id);
        let mut rec: RecMetadata = env.storage().persistent().get(&key).expect("REC not found");
        assert_eq!(rec.owner, from, "caller does not own this REC");
        assert!(!rec.retired, "REC already retired, cannot be resold");

        rec.owner = to;
        env.storage().persistent().set(&key, &rec);
    }

    /// Retirement: permanently locks a REC against resale and records an
    /// on-chain certificate of retirement. Maps to `retire_rec`.
    pub fn retire_rec(env: Env, token_id: u64, owner: Address, cert_hash: BytesN<32>) -> RetirementRecord {
        owner.require_auth();

        let rec_key = DataKey::Rec(token_id);
        let mut rec: RecMetadata = env.storage().persistent().get(&rec_key).expect("REC not found");
        assert_eq!(rec.owner, owner, "caller does not own this REC");
        assert!(!rec.retired, "REC already retired");

        let project: Project = env
            .storage()
            .persistent()
            .get(&DataKey::Project(rec.project_id))
            .expect("project not found");

        rec.retired = true;
        env.storage().persistent().set(&rec_key, &rec);

        let record = RetirementRecord {
            buyer: owner,
            producer: project.producer,
            quantity: rec.quantity,
            vintage: rec.vintage.clone(),
            retire_date: env.ledger().timestamp(),
            cert_hash,
        };
        env.storage()
            .persistent()
            .set(&DataKey::Retirement(token_id), &record);

        record
    }

    /// Read-only lookup used by the producer dashboard and oracle worker.
    pub fn get_project(env: Env, project_id: u64) -> Project {
        env.storage()
            .persistent()
            .get(&DataKey::Project(project_id))
            .expect("project not found")
    }

    /// Read-only lookup used by the buyer marketplace listing cards.
    pub fn get_rec_metadata(env: Env, token_id: u64) -> RecMetadata {
        env.storage()
            .persistent()
            .get(&DataKey::Rec(token_id))
            .expect("REC not found")
    }

    /// Read-only lookup used to render and verify the retirement certificate.
    pub fn get_retirement_record(env: Env, token_id: u64) -> RetirementRecord {
        env.storage()
            .persistent()
            .get(&DataKey::Retirement(token_id))
            .expect("retirement record not found")
    }
}