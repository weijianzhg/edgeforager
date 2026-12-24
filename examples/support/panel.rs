use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Row {
    pub day: i64,
    pub entry: i64,
    pub exit: i64,
    pub seen: Option<i64>,
    pub signal: Option<f64>,
    pub previous: Option<f64>,
    pub price: Option<f64>,
    pub later: Option<f64>,
    pub source: String,
}
