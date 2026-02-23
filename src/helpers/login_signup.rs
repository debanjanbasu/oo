#[must_use]
pub fn validate_username(username: &str) -> bool {
    (3..=256).contains(&username.len())
}

#[must_use]
pub fn validate_password(password: &str) -> bool {
    let mut flags = 0u8;
    (8..=256).contains(&password.len())
        && password.chars().any(|c| {
            flags |= match c {
                '0'..='9' => 1,
                'a'..='z' => 2,
                'A'..='Z' => 4,
                '!' | '@' | '#' | '$' | '%' | '^' | '&' | '*' | '(' | ')' | '_' | '+' | '-' => 8,
                _ => 0,
            };
            flags == 0xF
        })
}
