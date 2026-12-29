//! 測試用的假引擎：接受相同參數，只開連接埠，不碰真實音訊。
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let g = |k: &str| {
        a.iter()
            .position(|x| x == k)
            .map(|i| a[i + 1].clone())
            .unwrap()
    };
    let l = std::net::TcpListener::bind(format!("{}:{}", g("-e"), g("-p"))).unwrap();
    for s in l.incoming() {
        drop(s);
    }
}
