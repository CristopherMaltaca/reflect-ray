#[cfg(feature = "desktop")]
mod state;
#[cfg(feature = "desktop")]
mod views;

#[cfg(feature = "desktop")]
fn main() {
    views::viewport::run();
}

#[cfg(not(feature = "desktop"))]
fn main() {
    println!("studio-app foi compilado sem a feature desktop");
}
