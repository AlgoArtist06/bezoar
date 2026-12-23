//! Compares the JSON reader with another one, written apart from it, on each line of the files that it is given,
//! and on broken copies of those lines. It prints only counts, since real logs are private.

#[allow(dead_code)]
#[path = "json.rs"]
mod json_too;

use json::Json;
use json_too::Json as Other;

fn same(one: &Json, other: &Other) -> bool {
    match (one, other) {
        (Json::Null, Other::Null) => true,
        (Json::Bool(a), Other::Bool(b)) => a == b,
        (Json::Number(a), Other::Number(b)) | (Json::Text(a), Other::Text(b)) => a.as_slice() == b.as_bytes(),
        (Json::List(a), Other::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Json::Object(a), Other::Object(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|((k, a), (l, b))| k.as_slice() == l.as_bytes() && same(a, b))
        }
        _ => false,
    }
}

fn main() {
    let (mut lines, mut accepted, mut different) = (0u64, 0u64, 0u64);
    let mut seed = 1u64;
    let mut random = move |below: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % below.max(1)
    };
    for file in std::env::args().skip(1) {
        let Ok(bytes) = std::fs::read(&file) else { continue };
        for line in String::from_utf8_lossy(&bytes).lines() {
            let mut texts = vec![line.to_string()];
            let line: Vec<char> = line.chars().take(3_000).collect();
            for _ in 0..6 {
                let mut copy = line.clone();
                for _ in 0..random(3) + 1 {
                    let at = random(copy.len());
                    let odd = ['"', '\\', '{', '}', '[', ']', ',', ':', '0', '-', '.', 'e', 'u', ' ', '\u{1}', 'é'][random(16)];
                    match random(3) {
                        0 if !copy.is_empty() => copy.truncate(at),
                        1 if !copy.is_empty() => copy[at] = odd,
                        _ => copy.insert(at.min(copy.len()), odd),
                    }
                }
                texts.push(copy.into_iter().collect());
            }
            for text in texts {
                lines += 1;
                let is_same = match (json::parse(text.as_bytes()), json_too::parse(&text)) {
                    (Some(one), Some(other)) => {
                        accepted += 1;
                        same(&one, &other)
                    }
                    (None, None) => true,
                    _ => false,
                };
                if !is_same {
                    different += 1;
                }
            }
        }
    }
    println!("{lines} texts, {accepted} accepted by both, {different} read differently");
    std::process::exit(if different > 0 { 1 } else { 0 });
}
