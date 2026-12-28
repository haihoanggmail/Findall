fn main() {
    let a: Vec<String> = std::env::args().collect(); // cli <db> <thư mục> <truy vấn>
    if let Ok(d) = std::env::var("FINDALL_OCR_DIR") { findall_core::ocr::init(d.into()); }
    let mut c = findall_core::open(a[1].as_ref()).unwrap();
    println!("{:?}", findall_core::index(&mut c, a[2].as_ref(), &mut |_, _| {}).unwrap());
    for h in findall_core::search(&c, &a[3], &Default::default()).unwrap() { println!("{} | {}% | {}", h.name, h.score, h.matches[0].loc) }
}
