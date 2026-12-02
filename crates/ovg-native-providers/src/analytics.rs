//! Shared bounded point-summary contract. DataFusion owns execution.
use crate::Result;
use serde::Serialize;

#[derive(Serialize)]
pub struct Summary {
    pub count: u64,
    pub min_x: Option<f64>,
    pub min_y: Option<f64>,
    pub max_x: Option<f64>,
    pub max_y: Option<f64>,
    pub spatial: bool,
}

pub const MAX_POINTS: usize = 100_000;
pub fn validate_points(points: &[[f64; 2]]) -> Result<()> {
    if points.len() > MAX_POINTS || points.iter().flatten().any(|n| !n.is_finite()) {
        return Err("INVALID_POINTS");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_finite_points_only() {
        assert!(validate_points(&[]).is_ok());
        assert!(validate_points(&[[1., 2.], [3., 4.]]).is_ok());
        assert!(validate_points(&[[f64::NAN, 0.]]).is_err());
        assert!(validate_points(&vec![[0., 0.]; MAX_POINTS + 1]).is_err());
    }
}
