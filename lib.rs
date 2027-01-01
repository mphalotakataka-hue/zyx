// ZIYONX (ZYX) staking program - Solana DEVNET prototype. NOT AUDITED.
// The upgrade authority can still change the deployed program.
use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, Transfer};

declare_id!("EDrZf4j1MDjYtDxLPdGiciKvKpjFHic3BQtEQK2ps2nF");

const REWARDS: u64 = 4_000_000_000_000; // 4M ZYX
const APY_BPS: u128 = 1_000; // 10% a year
const YEAR: u128 = 31_536_000;

#[program]
pub mod zyx_staking {
    use super::*;

    pub fn initialize(ctx: Context<Initialize>) -> Result<()> {
        ctx.accounts.pool.bump = ctx.bumps.pool;
        ctx.accounts.pool.mint = ctx.accounts.mint.key();
        token::transfer(CpiContext::new(
            ctx.accounts.token_program.key(),
            Transfer {
                from: ctx.accounts.admin_token.to_account_info(),
                to: ctx.accounts.reward_vault.to_account_info(),
                authority: ctx.accounts.admin.to_account_info(),
            },
        ), REWARDS)
    }

    // One position per lock period, each with its own timer.
    pub fn open(ctx: Context<Open>, lock: i64) -> Result<()> {
        require!(
            matches!(lock, 86_400 | 604_800 | 2_592_000 | 7_776_000 | 31_536_000),
            ZyxError::BadLock
        );
        ctx.accounts.stake.last = Clock::get()?.unix_timestamp;
        Ok(())
    }

    pub fn stake_pos(ctx: Context<Position>, lock: i64, amount: u64) -> Result<()> {
        accrue(&mut ctx.accounts.stake)?;
        token::transfer(CpiContext::new(
            ctx.accounts.token_program.key(),
            Transfer {
                from: ctx.accounts.user_token.to_account_info(),
                to: ctx.accounts.stake_vault.to_account_info(),
                authority: ctx.accounts.user.to_account_info(),
            },
        ), amount)?;
        // adding to a period restarts that period's timer only
        ctx.accounts.stake.unlock = Clock::get()?.unix_timestamp + lock;
        ctx.accounts.stake.amount += amount;
        Ok(())
    }

    pub fn unstake_pos(ctx: Context<Position>, _lock: i64, amount: u64) -> Result<()> {
        require!(
            Clock::get()?.unix_timestamp >= ctx.accounts.stake.unlock,
            ZyxError::Locked
        );
        accrue(&mut ctx.accounts.stake)?;
        require!(amount <= ctx.accounts.stake.amount, ZyxError::TooMuch);
        ctx.accounts.stake.amount -= amount;
        let a = &ctx.accounts;
        pay(&a.token_program, &a.pool, a.user_token.to_account_info(),
            a.stake_vault.to_account_info(), amount)
    }

    pub fn claim_pos(ctx: Context<Position>, _lock: i64) -> Result<()> {
        accrue(&mut ctx.accounts.stake)?;
        let paid = ctx.accounts.stake.pending.min(ctx.accounts.reward_vault.amount);
        ctx.accounts.stake.pending -= paid;
        let a = &ctx.accounts;
        pay(&a.token_program, &a.pool, a.user_token.to_account_info(),
            a.reward_vault.to_account_info(), paid)
    }

    // unstake and claim below are for the single stake made before this update
    pub fn unstake(ctx: Context<Action>, amount: u64) -> Result<()> {
        require!(
            Clock::get()?.unix_timestamp >= ctx.accounts.stake.unlock,
            ZyxError::Locked
        );
        accrue(&mut ctx.accounts.stake)?;
        require!(amount <= ctx.accounts.stake.amount, ZyxError::TooMuch);
        ctx.accounts.stake.amount -= amount;
        let a = &ctx.accounts;
        pay(&a.token_program, &a.pool, a.user_token.to_account_info(),
            a.stake_vault.to_account_info(), amount)
    }

    pub fn claim(ctx: Context<Action>) -> Result<()> {
        accrue(&mut ctx.accounts.stake)?;
        let paid = ctx.accounts.stake.pending.min(ctx.accounts.reward_vault.amount);
        ctx.accounts.stake.pending -= paid;
        let a = &ctx.accounts;
        pay(&a.token_program, &a.pool, a.user_token.to_account_info(),
            a.reward_vault.to_account_info(), paid)
    }
}

fn accrue(s: &mut Account<Stake>) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    let secs = (now - s.last).max(0) as u128;
    s.pending += (s.amount as u128 * secs * APY_BPS / (10_000 * YEAR)) as u64;
    s.last = now;
    Ok(())
}

fn pay<'info>(
    token_program: &Program<'info, Token>,
    pool: &Account<'info, Pool>,
    to: AccountInfo<'info>,
    from: AccountInfo<'info>,
    amount: u64,
) -> Result<()> {
    let seeds: &[&[u8]] = &[b"pool", &[pool.bump]];
    token::transfer(CpiContext::new_with_signer(
        token_program.key(),
        Transfer { from, to, authority: pool.to_account_info() },
        &[seeds],
    ), amount)
}

#[derive(Accounts)]
pub struct Initialize<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(init, payer = admin, space = 41, seeds = [b"pool"], bump)]
    pub pool: Account<'info, Pool>,
    pub mint: Box<Account<'info, Mint>>,
    #[account(init, payer = admin, seeds = [b"stake_vault"], bump,
        token::mint = mint, token::authority = pool)]
    pub stake_vault: Box<Account<'info, TokenAccount>>,
    #[account(init, payer = admin, seeds = [b"reward_vault"], bump,
        token::mint = mint, token::authority = pool)]
    pub reward_vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, token::mint = mint, token::authority = admin)]
    pub admin_token: Box<Account<'info, TokenAccount>>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
    pub rent: Sysvar<'info, Rent>,
}

#[derive(Accounts)]
#[instruction(lock: i64)]
pub struct Open<'info> {
    #[account(mut)]
    pub user: Signer<'info>,
    #[account(init, payer = user, space = 40,
        seeds = [b"pos", user.key().as_ref(), lock.to_le_bytes().as_ref()], bump)]
    pub stake: Account<'info, Stake>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Action<'info> {
    pub user: Signer<'info>,
    #[account(seeds = [b"pool"], bump = pool.bump, has_one = mint)]
    pub pool: Account<'info, Pool>,
    #[account(mut, seeds = [b"stake2", user.key().as_ref()], bump)]
    pub stake: Account<'info, Stake>,
    pub mint: Box<Account<'info, Mint>>,
    #[account(mut, token::mint = mint, token::authority = user)]
    pub user_token: Box<Account<'info, TokenAccount>>,
    #[account(mut, seeds = [b"stake_vault"], bump)]
    pub stake_vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, seeds = [b"reward_vault"], bump)]
    pub reward_vault: Box<Account<'info, TokenAccount>>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
#[instruction(lock: i64)]
pub struct Position<'info> {
    pub user: Signer<'info>,
    #[account(seeds = [b"pool"], bump = pool.bump, has_one = mint)]
    pub pool: Account<'info, Pool>,
    #[account(mut, seeds = [b"pos", user.key().as_ref(), lock.to_le_bytes().as_ref()], bump)]
    pub stake: Account<'info, Stake>,
    pub mint: Box<Account<'info, Mint>>,
    #[account(mut, token::mint = mint, token::authority = user)]
    pub user_token: Box<Account<'info, TokenAccount>>,
    #[account(mut, seeds = [b"stake_vault"], bump)]
    pub stake_vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, seeds = [b"reward_vault"], bump)]
    pub reward_vault: Box<Account<'info, TokenAccount>>,
    pub token_program: Program<'info, Token>,
}

#[account]
pub struct Pool { pub bump: u8, pub mint: Pubkey }

#[account]
pub struct Stake { pub amount: u64, pub pending: u64, pub last: i64, pub unlock: i64 }

#[error_code]
pub enum ZyxError {
    #[msg("Not enough staked")]
    TooMuch,
    #[msg("Still locked")]
    Locked,
    #[msg("Invalid lock period")]
    BadLock,
}
