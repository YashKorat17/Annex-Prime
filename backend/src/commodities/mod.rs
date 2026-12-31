//! Commodities: everything that is about gold, silver and the other metals themselves, and nothing else. Their models
//! (models.rs), a company's metals and how their weights, touch and fine are checked (metals.rs), melting (melting.rs),
//! the purity pieces would melt to (meltestimates.rs), samples given to purity places to find their purity (touch.rs),
//! the prices of every minute (metalrates.rs), when their markets trade (calendar.rs) and MCX's quotes and expiries
//! (mcx.rs, market.rs). What any business uses, whatever it trades in (bills, customers, stock, works, files,
//! settings), is in crate::general.

pub mod calendar;
pub mod market;
pub mod mcx;
pub mod meltestimates;
pub mod melting;
pub mod metalrates;
pub mod metals;
pub mod models;
pub mod touch;
