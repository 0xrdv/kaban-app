#![cfg(test)]

use super::*;
use soroban_sdk::{testutils::Address as _, BytesN, Env, String, Symbol};

mod tests {
    use super::*;

    fn dummy_hash(env: &Env, seed: u8) -> BytesN<32> {
        let mut bytes = [0u8; 32];
        bytes[0] = seed;
        BytesN::from_array(env, &bytes)
    }

    #[test]
    fn test_happy_path_full_lifecycle_register_to_retire() {
        let env = Env::default();
        env.mock_all_auths();

        let admin = Address::generate(&env);
        let oracle = Address::generate(&env);
        let producer = Address::generate(&env);
        let buyer = Address::generate(&env);

        let contract_id = env.register(Kaban, ());
        let client = KabanClient::new(&env, &contract_id);

        let project_id = client.register_project(
            &producer,
            &String::from_str(&env, "Laguna Rooftop 50kW"),
            &String::from_str(&env, "solar"),
            &50,
            &dummy_hash(&env, 1),
        );
        client.approve_project(&admin, &project_id);

        let period = Symbol::new(&env, "p2026_03");
        client.submit_reading(&producer, &project_id, &period, &240, &dummy_hash(&env, 2));

        let token_id = client.verify_and_mint(
            &oracle,
            &project_id,
            &period,
            &String::from_str(&env, "PH"),
        );

        client.transfer_rec(&token_id, &producer, &buyer);
        let record = client.retire_rec(&token_id, &buyer, &dummy_hash(&env, 3));

        assert_eq!(record.buyer, buyer);
        assert_eq!(record.producer, producer);
        assert_eq!(record.quantity, 2);
    }

    #[test]
    #[should_panic(expected = "reading already submitted for this period")]
    fn test_edge_case_duplicate_reading_submission_fails() {
        let env = Env::default();
        env.mock_all_auths();

        let admin = Address::generate(&env);
        let producer = Address::generate(&env);

        let contract_id = env.register(Kaban, ());
        let client = KabanClient::new(&env, &contract_id);

        let project_id = client.register_project(
            &producer,
            &String::from_str(&env, "Laguna Rooftop 50kW"),
            &String::from_str(&env, "solar"),
            &50,
            &dummy_hash(&env, 1),
        );
        client.approve_project(&admin, &project_id);

        let period = Symbol::new(&env, "p2026_03");
        client.submit_reading(&producer, &project_id, &period, &240, &dummy_hash(&env, 2));
        // Second submission for the same project + period must panic.
        client.submit_reading(&producer, &project_id, &period, &200, &dummy_hash(&env, 4));
    }

    #[test]
    fn test_state_verification_rec_metadata_after_mint() {
        let env = Env::default();
        env.mock_all_auths();

        let admin = Address::generate(&env);
        let oracle = Address::generate(&env);
        let producer = Address::generate(&env);

        let contract_id = env.register(Kaban, ());
        let client = KabanClient::new(&env, &contract_id);

        let project_id = client.register_project(
            &producer,
            &String::from_str(&env, "Laguna Rooftop 50kW"),
            &String::from_str(&env, "solar"),
            &50,
            &dummy_hash(&env, 1),
        );
        client.approve_project(&admin, &project_id);

        let period = Symbol::new(&env, "p2026_03");
        client.submit_reading(&producer, &project_id, &period, &240, &dummy_hash(&env, 2));
        let token_id = client.verify_and_mint(
            &oracle,
            &project_id,
            &period,
            &String::from_str(&env, "PH"),
        );

        let rec = client.get_rec_metadata(&token_id);
        assert_eq!(rec.project_id, project_id);
        assert_eq!(rec.quantity, 2);
        assert_eq!(rec.owner, producer);
        assert_eq!(rec.retired, false);
    }

    #[test]
    #[should_panic(expected = "project not approved")]
    fn test_edge_case_submission_on_unapproved_project_fails() {
        let env = Env::default();
        env.mock_all_auths();

        let producer = Address::generate(&env);

        let contract_id = env.register(Kaban, ());
        let client = KabanClient::new(&env, &contract_id);

        let project_id = client.register_project(
            &producer,
            &String::from_str(&env, "Laguna Rooftop 50kW"),
            &String::from_str(&env, "solar"),
            &50,
            &dummy_hash(&env, 1),
        );
        // No approve_project call -> submission must panic.
        let period = Symbol::new(&env, "p2026_03");
        client.submit_reading(&producer, &project_id, &period, &240, &dummy_hash(&env, 2));
    }

    #[test]
    fn test_state_verification_retirement_record_after_retire() {
        let env = Env::default();
        env.mock_all_auths();

        let admin = Address::generate(&env);
        let oracle = Address::generate(&env);
        let producer = Address::generate(&env);
        let buyer = Address::generate(&env);

        let contract_id = env.register(Kaban, ());
        let client = KabanClient::new(&env, &contract_id);

        let project_id = client.register_project(
            &producer,
            &String::from_str(&env, "Laguna Rooftop 50kW"),
            &String::from_str(&env, "solar"),
            &50,
            &dummy_hash(&env, 1),
        );
        client.approve_project(&admin, &project_id);

        let period = Symbol::new(&env, "p2026_03");
        client.submit_reading(&producer, &project_id, &period, &240, &dummy_hash(&env, 2));
        let token_id = client.verify_and_mint(
            &oracle,
            &project_id,
            &period,
            &String::from_str(&env, "PH"),
        );
        client.transfer_rec(&token_id, &producer, &buyer);
        client.retire_rec(&token_id, &buyer, &dummy_hash(&env, 3));

        let rec = client.get_rec_metadata(&token_id);
        assert_eq!(rec.retired, true);

        let record = client.get_retirement_record(&token_id);
        assert_eq!(record.buyer, buyer);
        assert_eq!(record.producer, producer);
        assert_eq!(record.quantity, 2);
        assert_eq!(record.vintage, period);
    }
}