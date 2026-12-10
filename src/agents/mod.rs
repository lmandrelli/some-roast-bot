mod ask;
pub mod coach;
pub mod feedback;
mod images;
mod intent;
mod links;
mod preambles;
mod prompt;
mod research;
pub mod roast;

pub mod llm;

pub use ask::ask;
pub use research::research;
pub use roast::{roast_channel, roast_microsoft, roast_truth};

#[cfg(test)]
mod eval;
