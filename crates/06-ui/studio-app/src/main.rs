#[cfg(feature = "native-viewport-poc")]
mod native_viewport_poc;
#[cfg(all(feature = "desktop", not(feature = "native-viewport-poc")))]
mod state;
#[cfg(all(feature = "desktop", not(feature = "native-viewport-poc")))]
mod views;

#[cfg(all(feature = "desktop", not(feature = "native-viewport-poc")))]
fn main() {
    views::viewport::run();
}

#[cfg(feature = "native-viewport-poc")]
fn main() {
    native_viewport_poc::run();
}

#[cfg(all(not(feature = "desktop"), not(feature = "native-viewport-poc")))]
fn main() {
    println!("studio-app foi compilado sem a feature desktop");
}
