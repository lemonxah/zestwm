pub const VARIABLE: &str = "ZESTWM_WATCHED_BY";
pub const CRASHED: u8 = 101;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watched {
    pub by: u32,
    pub crashes: u32,
}

impl Watched {
    pub fn written(self) -> String {
        format!("{} {}", self.by, self.crashes)
    }
}
