#![no_std]

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, Address, Env};

#[derive(Clone)]
#[contracttype]
pub struct PriceData {
    pub price: i128,
    pub timestamp: u64,
}

#[derive(Clone)]
#[contracttype]
enum DataKey {
    Initialized,
    Admin,
    Price,
    Timestamp,
}

#[contracterror]
#[derive(Copy, Clone, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    NotAuthorized = 3,
    InvalidPrice = 4,
}

#[contract]
pub struct MockOracle;

#[contractimpl]
impl MockOracle {
    pub fn initialize(env: Env, admin: Address, price: i128, timestamp: u64) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Initialized) {
            return Err(Error::AlreadyInitialized);
        }
        if price <= 0 {
            return Err(Error::InvalidPrice);
        }
        admin.require_auth();

        env.storage().instance().set(&DataKey::Initialized, &true);
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Price, &price);
        env.storage().instance().set(&DataKey::Timestamp, &timestamp);
        Ok(())
    }

    pub fn set_sbtc_price(env: Env, admin: Address, price: i128, timestamp: u64) -> Result<(), Error> {
        require_admin(&env, &admin)?;
        if price <= 0 {
            return Err(Error::InvalidPrice);
        }
        env.storage().instance().set(&DataKey::Price, &price);
        env.storage().instance().set(&DataKey::Timestamp, &timestamp);
        Ok(())
    }

    pub fn get_sbtc_price(env: Env) -> Result<PriceData, Error> {
        if !env.storage().instance().has(&DataKey::Initialized) {
            return Err(Error::NotInitialized);
        }
        let price: i128 = env.storage().instance().get(&DataKey::Price).ok_or(Error::NotInitialized)?;
        let timestamp: u64 = env
            .storage()
            .instance()
            .get(&DataKey::Timestamp)
            .ok_or(Error::NotInitialized)?;
        Ok(PriceData { price, timestamp })
    }
}

fn require_admin(env: &Env, admin: &Address) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Initialized) {
        return Err(Error::NotInitialized);
    }
    let stored: Address = env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotInitialized)?;
    if &stored != admin {
        return Err(Error::NotAuthorized);
    }
    admin.require_auth();
    Ok(())
}
