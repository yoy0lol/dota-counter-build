//! Prints recommendations as JSON lines: dump <matches.db> <constants.json> <enemy,enemy,...>
use counter_build::{engine, store};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let c = engine::Constants::parse(&serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap()).unwrap();
    let t = std::time::Instant::now();
    let db = store::open(a[1].as_ref()).unwrap();
    let ctx = store::load(&db, &c, &store::choose_patch(&db, &c).unwrap().0).unwrap();
    eprintln!("loaded in {:?}", t.elapsed());
    let foes: Vec<i64> = a[3].split(',').map(|x| x.parse().unwrap()).collect();
    let t = std::time::Instant::now();
    for h in &c.heroes {
        let e: Vec<i64> = foes.iter().copied().filter(|x| *x != h.id).collect();
        println!("{}", engine::recommend(&c, &ctx, h.id, 0, &e));
    }
    eprintln!("{} heroes in {:?}", c.heroes.len(), t.elapsed());
}
