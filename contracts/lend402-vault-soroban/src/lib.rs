#![no_std]

use soroban_sdk::{
    contract, contractclient, contracterror, contractimpl, contracttype, symbol_short, token, Address, Env,
    Symbol,
};

const COLLATERAL_RATIO_BPS: i128 = 15_000;
const LIQUIDATION_RATIO_BPS: i128 = 12_500;
const LIQUIDATION_BONUS_BPS: i128 = 500;
const PROTOCOL_FEE_BPS: i128 = 30;
const LP_INTEREST_RATE_BPS: i128 = 200;

const SECONDS_PER_YEAR: u64 = 31_536_000;
const PRECISION: i128 = 100_000_000;
const MAX_ORACLE_AGE_SECONDS: u64 = 3_600;
const USDCX_PRICE_USD8: i128 = 100_000_000;
const MIN_BORROW_AMOUNT: i128 = 1_000;
const MAX_BORROW_AMOUNT: i128 = 10_000_000_000;

#[contracterror]
#[derive(Copy, Clone, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    NotAuthorized = 100,
    Paused = 101,
    InvalidAmount = 102,
    InsufficientCollateral = 103,
    InsufficientLiquidity = 104,
    OracleStale = 105,
    OracleFailure = 106,
    PositionNotFound = 107,
    PositionHealthy = 108,
    PositionExists = 109,
    TransferFailed = 110,
    BelowMinBorrow = 112,
    AboveMaxBorrow = 113,
    RepayExceedsDebt = 114,
    ZeroCollateral = 115,
    LpAlreadyDeposited = 116,
    LpNoDeposit = 117,
    WithdrawalTooLarge = 118,
    PriceZero = 119,
    MerchantInvalid = 120,
}

#[derive(Clone)]
#[contracttype]
pub struct PriceData {
    pub price: i128,
    pub timestamp: u64,
}

#[derive(Clone)]
#[contracttype]
pub struct LpDeposit {
    pub deposited_usdcx: i128,
    pub deposit_index: i128,
    pub deposit_time: u64,
}

#[derive(Clone)]
#[contracttype]
pub struct BorrowPosition {
    pub collateral_sbtc: i128,
    pub principal_usdcx: i128,
    pub borrow_index: i128,
    pub origination_time: u64,
    pub merchant_address: Address,
    pub is_active: bool,
}

#[derive(Clone)]
#[contracttype]
pub struct VaultStats {
    pub total_lp_deposits: i128,
    pub total_borrowed: i128,
    pub total_collateral_locked: i128,
    pub protocol_fee_reserve: i128,
    pub global_interest_index: i128,
    pub last_accrual_time: u64,
    pub cached_sbtc_price: i128,
    pub cached_sbtc_updated_at: u64,
    pub loan_nonce: u64,
    pub is_paused: bool,
    pub free_liquidity: i128,
}

#[derive(Clone)]
#[contracttype]
pub struct BorrowQuote {
    pub required_collateral_sbtc: i128,
    pub origination_fee_usdcx: i128,
    pub net_payment_usdcx: i128,
    pub sbtc_price_usd8: i128,
    pub usdcx_price_usd8: i128,
    pub collateral_ratio_bps: i128,
}

#[derive(Clone)]
#[contracttype]
enum DataKey {
    Initialized,
    Admin,
    Usdcx,
    Sbtc,
    Oracle,
    VaultPaused,
    TotalLpDeposits,
    TotalBorrowed,
    ProtocolFeeReserve,
    TotalCollateralLocked,
    LoanNonce,
    GlobalInterestIndex,
    LastAccrualTime,
    CachedSbtcPrice,
    CachedSbtcPriceUpdatedAt,
    LpDeposit(Address),
    BorrowPosition(Address, u64),
    BorrowerActiveLoan(Address),
    ActiveLoanBorrower(u64),
}

#[contractclient(name = "OracleClient")]
pub trait OracleTrait {
    fn get_sbtc_price(env: Env) -> PriceData;
}

#[contract]
pub struct Lend402VaultSoroban;

#[contractimpl]
impl Lend402VaultSoroban {
    pub fn initialize(env: Env, admin: Address, usdcx: Address, sbtc: Address, oracle: Address) -> Result<(), Error> {
        if env.storage().instance().has(&DataKey::Initialized) {
            return Err(Error::AlreadyInitialized);
        }
        admin.require_auth();

        env.storage().instance().set(&DataKey::Initialized, &true);
        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage().instance().set(&DataKey::Usdcx, &usdcx);
        env.storage().instance().set(&DataKey::Sbtc, &sbtc);
        env.storage().instance().set(&DataKey::Oracle, &oracle);
        env.storage().instance().set(&DataKey::VaultPaused, &false);
        env.storage().instance().set(&DataKey::TotalLpDeposits, &0_i128);
        env.storage().instance().set(&DataKey::TotalBorrowed, &0_i128);
        env.storage().instance().set(&DataKey::ProtocolFeeReserve, &0_i128);
        env.storage().instance().set(&DataKey::TotalCollateralLocked, &0_i128);
        env.storage().instance().set(&DataKey::LoanNonce, &0_u64);
        env.storage().instance().set(&DataKey::GlobalInterestIndex, &PRECISION);
        env.storage().instance().set(&DataKey::LastAccrualTime, &0_u64);
        env.storage().instance().set(&DataKey::CachedSbtcPrice, &0_i128);
        env.storage().instance().set(&DataKey::CachedSbtcPriceUpdatedAt, &0_u64);

        Ok(())
    }

    pub fn pause_vault(env: Env) -> Result<(), Error> {
        require_admin(&env)?;
        env.storage().instance().set(&DataKey::VaultPaused, &true);
        Ok(())
    }

    pub fn unpause_vault(env: Env) -> Result<(), Error> {
        require_admin(&env)?;
        env.storage().instance().set(&DataKey::VaultPaused, &false);
        Ok(())
    }

    pub fn collect_protocol_fees(env: Env) -> Result<i128, Error> {
        require_admin(&env)?;
        let fees = get_i128(&env, DataKey::ProtocolFeeReserve);
        if fees <= 0 {
            return Err(Error::InvalidAmount);
        }
        env.storage().instance().set(&DataKey::ProtocolFeeReserve, &0_i128);
        transfer_usdcx_out(&env, &get_admin(&env)?, fees)?;
        Ok(fees)
    }

    pub fn refresh_price_cache(env: Env) -> Result<PriceData, Error> {
        let p = fetch_live_sbtc_price(&env)?;
        cache_sbtc_price(&env, p.price, p.timestamp);
        Ok(p)
    }

    pub fn deposit_liquidity(env: Env, depositor: Address, amount_usdcx: i128) -> Result<i128, Error> {
        depositor.require_auth();
        ensure_not_paused(&env)?;
        accrue_interest(&env)?;

        if amount_usdcx <= 0 {
            return Err(Error::InvalidAmount);
        }
        if env.storage().persistent().has(&DataKey::LpDeposit(depositor.clone())) {
            return Err(Error::LpAlreadyDeposited);
        }

        transfer_usdcx_in(&env, &depositor, amount_usdcx)?;

        let dep = LpDeposit {
            deposited_usdcx: amount_usdcx,
            deposit_index: get_i128(&env, DataKey::GlobalInterestIndex),
            deposit_time: now(&env),
        };
        env.storage().persistent().set(&DataKey::LpDeposit(depositor), &dep);
        let total = get_i128(&env, DataKey::TotalLpDeposits) + amount_usdcx;
        env.storage().instance().set(&DataKey::TotalLpDeposits, &total);
        Ok(amount_usdcx)
    }

    pub fn withdraw_liquidity(env: Env, depositor: Address, amount_usdcx: i128) -> Result<i128, Error> {
        depositor.require_auth();
        ensure_not_paused(&env)?;
        accrue_interest(&env)?;

        let key = DataKey::LpDeposit(depositor.clone());
        let dep: LpDeposit = env.storage().persistent().get(&key).ok_or(Error::LpNoDeposit)?;

        let current_index = get_i128(&env, DataKey::GlobalInterestIndex);
        let accrued_total = fp_mul(dep.deposited_usdcx, fp_div(current_index, dep.deposit_index));
        let withdraw_amt = if amount_usdcx == 0 { accrued_total } else { amount_usdcx };

        if withdraw_amt > accrued_total {
            return Err(Error::WithdrawalTooLarge);
        }
        let free_liquidity = get_i128(&env, DataKey::TotalLpDeposits) - get_i128(&env, DataKey::TotalBorrowed);
        if withdraw_amt > free_liquidity {
            return Err(Error::InsufficientLiquidity);
        }

        if withdraw_amt == accrued_total {
            env.storage().persistent().remove(&key);
        } else {
            let remaining_principal = dep.deposited_usdcx - fp_mul(dep.deposited_usdcx, fp_div(withdraw_amt, accrued_total));
            let updated = LpDeposit {
                deposited_usdcx: remaining_principal,
                deposit_index: current_index,
                deposit_time: dep.deposit_time,
            };
            env.storage().persistent().set(&key, &updated);
        }

        let total_lp = get_i128(&env, DataKey::TotalLpDeposits);
        let new_total_lp = if total_lp >= dep.deposited_usdcx {
            total_lp - dep.deposited_usdcx
        } else {
            0
        };
        env.storage().instance().set(&DataKey::TotalLpDeposits, &new_total_lp);
        transfer_usdcx_out(&env, &depositor, withdraw_amt)?;
        Ok(withdraw_amt)
    }

    pub fn borrow_and_pay(
        env: Env,
        borrower: Address,
        merchant_address: Address,
        amount_usdcx: i128,
        collateral_sbtc: i128,
    ) -> Result<u64, Error> {
        borrower.require_auth();
        ensure_not_paused(&env)?;
        accrue_interest(&env)?;

        if amount_usdcx < MIN_BORROW_AMOUNT {
            return Err(Error::BelowMinBorrow);
        }
        if amount_usdcx > MAX_BORROW_AMOUNT {
            return Err(Error::AboveMaxBorrow);
        }
        if collateral_sbtc <= 0 {
            return Err(Error::ZeroCollateral);
        }
        if borrower == merchant_address {
            return Err(Error::MerchantInvalid);
        }
        if env
            .storage()
            .persistent()
            .has(&DataKey::BorrowerActiveLoan(borrower.clone()))
        {
            return Err(Error::PositionExists);
        }

        let p = fetch_live_sbtc_price(&env)?;
        cache_sbtc_price(&env, p.price, p.timestamp);
        let min_sbtc_required = min_collateral_for_borrow(amount_usdcx, p.price, USDCX_PRICE_USD8);
        if collateral_sbtc < min_sbtc_required {
            return Err(Error::InsufficientCollateral);
        }

        let free_liquidity = get_i128(&env, DataKey::TotalLpDeposits) - get_i128(&env, DataKey::TotalBorrowed);
        if amount_usdcx > free_liquidity {
            return Err(Error::InsufficientLiquidity);
        }

        let protocol_fee = bps_of(amount_usdcx, PROTOCOL_FEE_BPS);
        let net_payment = amount_usdcx - protocol_fee;

        transfer_sbtc_in(&env, &borrower, collateral_sbtc)?;
        transfer_usdcx_out(&env, &merchant_address, net_payment)?;

        let loan_id = get_u64(&env, DataKey::LoanNonce) + 1;
        env.storage().instance().set(&DataKey::LoanNonce, &loan_id);
        env.storage()
            .instance()
            .set(&DataKey::TotalBorrowed, &(get_i128(&env, DataKey::TotalBorrowed) + amount_usdcx));
        env.storage().instance().set(
            &DataKey::TotalCollateralLocked,
            &(get_i128(&env, DataKey::TotalCollateralLocked) + collateral_sbtc),
        );
        env.storage().instance().set(
            &DataKey::ProtocolFeeReserve,
            &(get_i128(&env, DataKey::ProtocolFeeReserve) + protocol_fee),
        );

        let pos = BorrowPosition {
            collateral_sbtc,
            principal_usdcx: amount_usdcx,
            borrow_index: get_i128(&env, DataKey::GlobalInterestIndex),
            origination_time: now(&env),
            merchant_address,
            is_active: true,
        };
        env.storage()
            .persistent()
            .set(&DataKey::BorrowPosition(borrower.clone(), loan_id), &pos);
        env.storage()
            .persistent()
            .set(&DataKey::BorrowerActiveLoan(borrower.clone()), &loan_id);
        env.storage()
            .persistent()
            .set(&DataKey::ActiveLoanBorrower(loan_id), &borrower);

        env.events().publish((symbol_short!("borrow"), borrower), loan_id);
        Ok(loan_id)
    }

    pub fn repay_loan(env: Env, borrower: Address, loan_id: u64, repay_usdcx: i128) -> Result<bool, Error> {
        borrower.require_auth();
        ensure_not_paused(&env)?;
        accrue_interest(&env)?;

        if repay_usdcx <= 0 {
            return Err(Error::InvalidAmount);
        }

        let active: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::BorrowerActiveLoan(borrower.clone()))
            .ok_or(Error::PositionNotFound)?;
        if active != loan_id {
            return Err(Error::PositionNotFound);
        }
        let pos_key = DataKey::BorrowPosition(borrower.clone(), loan_id);
        let mut pos: BorrowPosition = env.storage().persistent().get(&pos_key).ok_or(Error::PositionNotFound)?;
        if !pos.is_active {
            return Err(Error::PositionNotFound);
        }

        let total_debt = compute_debt(&env, pos.principal_usdcx, pos.borrow_index);
        if repay_usdcx > total_debt {
            return Err(Error::RepayExceedsDebt);
        }

        transfer_usdcx_in(&env, &borrower, repay_usdcx)?;
        let is_full = repay_usdcx == total_debt;

        if is_full {
            transfer_sbtc_out(&env, &borrower, pos.collateral_sbtc)?;
            pos.is_active = false;
            env.storage().persistent().set(&pos_key, &pos);
            env.storage().persistent().remove(&DataKey::BorrowerActiveLoan(borrower.clone()));
            env.storage().persistent().remove(&DataKey::ActiveLoanBorrower(loan_id));
            env.storage()
                .instance()
                .set(&DataKey::TotalBorrowed, &(get_i128(&env, DataKey::TotalBorrowed) - pos.principal_usdcx));
            env.storage().instance().set(
                &DataKey::TotalCollateralLocked,
                &(get_i128(&env, DataKey::TotalCollateralLocked) - pos.collateral_sbtc),
            );
        } else {
            pos.principal_usdcx = total_debt - repay_usdcx;
            pos.borrow_index = get_i128(&env, DataKey::GlobalInterestIndex);
            env.storage().persistent().set(&pos_key, &pos);
        }

        Ok(is_full)
    }

    pub fn liquidate(env: Env, liquidator: Address, borrower: Address, loan_id: u64) -> Result<i128, Error> {
        liquidator.require_auth();
        ensure_not_paused(&env)?;
        accrue_interest(&env)?;

        let stored_borrower: Address = env
            .storage()
            .persistent()
            .get(&DataKey::ActiveLoanBorrower(loan_id))
            .ok_or(Error::PositionNotFound)?;
        if stored_borrower != borrower {
            return Err(Error::PositionNotFound);
        }

        let pos_key = DataKey::BorrowPosition(borrower.clone(), loan_id);
        let mut pos: BorrowPosition = env.storage().persistent().get(&pos_key).ok_or(Error::PositionNotFound)?;
        if !pos.is_active {
            return Err(Error::PositionNotFound);
        }

        let p = fetch_live_sbtc_price(&env)?;
        cache_sbtc_price(&env, p.price, p.timestamp);

        let total_debt = compute_debt(&env, pos.principal_usdcx, pos.borrow_index);
        let healthy = is_position_healthy(
            pos.collateral_sbtc,
            total_debt,
            p.price,
            USDCX_PRICE_USD8,
            LIQUIDATION_RATIO_BPS,
        );
        if healthy {
            return Err(Error::PositionHealthy);
        }

        let bonus = bps_of(pos.collateral_sbtc, LIQUIDATION_BONUS_BPS);
        let seize = core::cmp::min(pos.collateral_sbtc + bonus, pos.collateral_sbtc);

        transfer_usdcx_in(&env, &liquidator, total_debt)?;
        transfer_sbtc_out(&env, &liquidator, seize)?;

        pos.is_active = false;
        env.storage().persistent().set(&pos_key, &pos);
        env.storage().persistent().remove(&DataKey::BorrowerActiveLoan(borrower));
        env.storage().persistent().remove(&DataKey::ActiveLoanBorrower(loan_id));
        env.storage()
            .instance()
            .set(&DataKey::TotalBorrowed, &(get_i128(&env, DataKey::TotalBorrowed) - pos.principal_usdcx));
        env.storage().instance().set(
            &DataKey::TotalCollateralLocked,
            &(get_i128(&env, DataKey::TotalCollateralLocked) - pos.collateral_sbtc),
        );

        Ok(seize)
    }

    pub fn get_vault_stats(env: Env) -> Result<VaultStats, Error> {
        ensure_initialized(&env)?;
        let total_lp_deposits = get_i128(&env, DataKey::TotalLpDeposits);
        let total_borrowed = get_i128(&env, DataKey::TotalBorrowed);
        Ok(VaultStats {
            total_lp_deposits,
            total_borrowed,
            total_collateral_locked: get_i128(&env, DataKey::TotalCollateralLocked),
            protocol_fee_reserve: get_i128(&env, DataKey::ProtocolFeeReserve),
            global_interest_index: get_i128(&env, DataKey::GlobalInterestIndex),
            last_accrual_time: get_u64(&env, DataKey::LastAccrualTime),
            cached_sbtc_price: get_i128(&env, DataKey::CachedSbtcPrice),
            cached_sbtc_updated_at: get_u64(&env, DataKey::CachedSbtcPriceUpdatedAt),
            loan_nonce: get_u64(&env, DataKey::LoanNonce),
            is_paused: get_bool(&env, DataKey::VaultPaused),
            free_liquidity: total_lp_deposits - total_borrowed,
        })
    }

    pub fn get_position(env: Env, borrower: Address, loan_id: u64) -> Result<BorrowPosition, Error> {
        ensure_initialized(&env)?;
        env.storage()
            .persistent()
            .get(&DataKey::BorrowPosition(borrower, loan_id))
            .ok_or(Error::PositionNotFound)
    }

    pub fn get_active_loan_id(env: Env, borrower: Address) -> Result<u64, Error> {
        ensure_initialized(&env)?;
        env.storage()
            .persistent()
            .get(&DataKey::BorrowerActiveLoan(borrower))
            .ok_or(Error::PositionNotFound)
    }

    pub fn get_lp_balance(env: Env, depositor: Address) -> Result<i128, Error> {
        ensure_initialized(&env)?;
        let dep: LpDeposit = env
            .storage()
            .persistent()
            .get(&DataKey::LpDeposit(depositor))
            .ok_or(Error::LpNoDeposit)?;
        let accrued = fp_mul(
            dep.deposited_usdcx,
            fp_div(get_i128(&env, DataKey::GlobalInterestIndex), dep.deposit_index),
        );
        Ok(accrued)
    }

    pub fn get_health_factor(env: Env, borrower: Address, loan_id: u64) -> Result<i128, Error> {
        let pos: BorrowPosition = env
            .storage()
            .persistent()
            .get(&DataKey::BorrowPosition(borrower, loan_id))
            .ok_or(Error::PositionNotFound)?;
        let sbtc_price = get_validated_cached_sbtc_price(&env)?;
        let debt = compute_debt(&env, pos.principal_usdcx, pos.borrow_index);
        let collateral_value = sbtc_to_usdcx_value(pos.collateral_sbtc, sbtc_price, USDCX_PRICE_USD8);
        let liq_threshold = bps_of(debt, LIQUIDATION_RATIO_BPS);
        if liq_threshold == 0 {
            return Ok(PRECISION);
        }
        Ok(fp_div(collateral_value, liq_threshold))
    }

    pub fn simulate_borrow(env: Env, amount_usdcx: i128) -> Result<BorrowQuote, Error> {
        let sbtc_price = get_validated_cached_sbtc_price(&env)?;
        let min_sbtc = min_collateral_for_borrow(amount_usdcx, sbtc_price, USDCX_PRICE_USD8);
        let fee = bps_of(amount_usdcx, PROTOCOL_FEE_BPS);
        Ok(BorrowQuote {
            required_collateral_sbtc: min_sbtc,
            origination_fee_usdcx: fee,
            net_payment_usdcx: amount_usdcx - fee,
            sbtc_price_usd8: sbtc_price,
            usdcx_price_usd8: USDCX_PRICE_USD8,
            collateral_ratio_bps: COLLATERAL_RATIO_BPS,
        })
    }
}

fn ensure_initialized(env: &Env) -> Result<(), Error> {
    if !env.storage().instance().has(&DataKey::Initialized) {
        return Err(Error::NotInitialized);
    }
    Ok(())
}

fn require_admin(env: &Env) -> Result<(), Error> {
    ensure_initialized(env)?;
    let admin: Address = env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotAuthorized)?;
    admin.require_auth();
    Ok(())
}

fn get_admin(env: &Env) -> Result<Address, Error> {
    ensure_initialized(env)?;
    env.storage().instance().get(&DataKey::Admin).ok_or(Error::NotAuthorized)
}

fn ensure_not_paused(env: &Env) -> Result<(), Error> {
    ensure_initialized(env)?;
    if get_bool(env, DataKey::VaultPaused) {
        return Err(Error::Paused);
    }
    Ok(())
}

fn now(env: &Env) -> u64 {
    env.ledger().timestamp()
}

fn get_i128(env: &Env, key: DataKey) -> i128 {
    env.storage().instance().get(&key).unwrap_or(0_i128)
}

fn get_u64(env: &Env, key: DataKey) -> u64 {
    env.storage().instance().get(&key).unwrap_or(0_u64)
}

fn get_bool(env: &Env, key: DataKey) -> bool {
    env.storage().instance().get(&key).unwrap_or(false)
}

fn fp_mul(a: i128, b: i128) -> i128 {
    (a * b) / PRECISION
}

fn fp_div(a: i128, b: i128) -> i128 {
    if b == 0 {
        0
    } else {
        (a * PRECISION) / b
    }
}

fn bps_of(value: i128, bps: i128) -> i128 {
    (value * bps) / 10_000
}

fn accrue_interest(env: &Env) -> Result<(), Error> {
    ensure_initialized(env)?;
    let now_ts = now(env);
    let last = get_u64(env, DataKey::LastAccrualTime);
    if last == 0 {
        env.storage().instance().set(&DataKey::LastAccrualTime, &now_ts);
        return Ok(());
    }
    let dt = now_ts.saturating_sub(last);
    let old_index = get_i128(env, DataKey::GlobalInterestIndex);
    let numerator = LP_INTEREST_RATE_BPS * dt as i128;
    let denominator = 10_000_i128 * SECONDS_PER_YEAR as i128;
    let rate_factor = if denominator == 0 {
        0
    } else {
        (numerator * PRECISION) / denominator
    };
    let new_index = old_index + fp_mul(old_index, rate_factor);
    env.storage().instance().set(&DataKey::GlobalInterestIndex, &new_index);
    env.storage().instance().set(&DataKey::LastAccrualTime, &now_ts);
    Ok(())
}

fn compute_debt(env: &Env, principal_usdcx: i128, borrow_index: i128) -> i128 {
    if borrow_index == 0 {
        return principal_usdcx;
    }
    fp_mul(principal_usdcx, fp_div(get_i128(env, DataKey::GlobalInterestIndex), borrow_index))
}

fn fetch_live_sbtc_price(env: &Env) -> Result<PriceData, Error> {
    ensure_initialized(env)?;
    let oracle: Address = env.storage().instance().get(&DataKey::Oracle).ok_or(Error::OracleFailure)?;
    let pd = OracleClient::new(env, &oracle).get_sbtc_price();
    if pd.price <= 0 {
        return Err(Error::PriceZero);
    }
    let now_ts = now(env);
    let age = now_ts.saturating_sub(pd.timestamp);
    if age > MAX_ORACLE_AGE_SECONDS {
        return Err(Error::OracleStale);
    }
    Ok(pd)
}

fn cache_sbtc_price(env: &Env, price: i128, timestamp: u64) {
    env.storage().instance().set(&DataKey::CachedSbtcPrice, &price);
    env.storage().instance().set(&DataKey::CachedSbtcPriceUpdatedAt, &timestamp);
}

fn get_validated_cached_sbtc_price(env: &Env) -> Result<i128, Error> {
    let price = get_i128(env, DataKey::CachedSbtcPrice);
    let ts = get_u64(env, DataKey::CachedSbtcPriceUpdatedAt);
    if price <= 0 {
        return Err(Error::PriceZero);
    }
    let age = now(env).saturating_sub(ts);
    if age > MAX_ORACLE_AGE_SECONDS {
        return Err(Error::OracleStale);
    }
    Ok(price)
}

fn sbtc_to_usdcx_value(collateral_sbtc: i128, sbtc_price: i128, usdcx_price: i128) -> i128 {
    if sbtc_price <= 0 || usdcx_price <= 0 {
        0
    } else {
        (collateral_sbtc * sbtc_price) / (usdcx_price * 100)
    }
}

fn is_position_healthy(
    collateral_sbtc: i128,
    debt_usdcx: i128,
    sbtc_price: i128,
    usdcx_price: i128,
    threshold_bps: i128,
) -> bool {
    let collateral_value = sbtc_to_usdcx_value(collateral_sbtc, sbtc_price, usdcx_price);
    let required_collateral = bps_of(debt_usdcx, threshold_bps);
    collateral_value >= required_collateral
}

fn min_collateral_for_borrow(borrow_usdcx: i128, sbtc_price: i128, usdcx_price: i128) -> i128 {
    if sbtc_price <= 0 || usdcx_price <= 0 {
        0
    } else {
        let required_usdcx_value = bps_of(borrow_usdcx, COLLATERAL_RATIO_BPS);
        ((required_usdcx_value * usdcx_price) * 100) / sbtc_price
    }
}

fn transfer_usdcx_in(env: &Env, from: &Address, amount: i128) -> Result<(), Error> {
    let usdcx: Address = env.storage().instance().get(&DataKey::Usdcx).ok_or(Error::TransferFailed)?;
    token::Client::new(env, &usdcx).transfer(from, &env.current_contract_address(), &amount);
    Ok(())
}

fn transfer_usdcx_out(env: &Env, to: &Address, amount: i128) -> Result<(), Error> {
    let usdcx: Address = env.storage().instance().get(&DataKey::Usdcx).ok_or(Error::TransferFailed)?;
    token::Client::new(env, &usdcx).transfer(&env.current_contract_address(), to, &amount);
    Ok(())
}

fn transfer_sbtc_in(env: &Env, from: &Address, amount: i128) -> Result<(), Error> {
    let sbtc: Address = env.storage().instance().get(&DataKey::Sbtc).ok_or(Error::TransferFailed)?;
    token::Client::new(env, &sbtc).transfer(from, &env.current_contract_address(), &amount);
    Ok(())
}

fn transfer_sbtc_out(env: &Env, to: &Address, amount: i128) -> Result<(), Error> {
    let sbtc: Address = env.storage().instance().get(&DataKey::Sbtc).ok_or(Error::TransferFailed)?;
    token::Client::new(env, &sbtc).transfer(&env.current_contract_address(), to, &amount);
    Ok(())
}
