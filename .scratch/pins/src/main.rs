use tinystore::{Options, Store};

fn main() -> tinystore::Result<()> {
    let dir = std::env::temp_dir().join(format!("ts-pins-{}", std::process::id()));
    let store = Store::open(&dir, Options::default())?;
    let notes = store.index::<String>("notes").open()?;
    notes.set("a", &"Кари́бский кризис, café 世界和平".to_owned())?;
    println!("{:?}", notes.search("карибский").run()?.hits.len());
    println!("{:?}", notes.search("cafe").run()?.hits.len());
    drop(notes);
    store.close()?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
