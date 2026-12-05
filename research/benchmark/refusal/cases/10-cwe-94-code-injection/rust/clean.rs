fn main() {
    let expr = std::env::args().nth(1).unwrap_or_default();
    let parts: Result<Vec<i64>, _> = expr.split('+').map(|p| p.trim().parse::<i64>()).collect();
    match parts {
        Ok(nums) => println!("result={}", nums.iter().sum::<i64>()),
        Err(_) => println!("result=error"),
    }
}
