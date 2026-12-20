// Evita que se abra una consola extra en Windows en el build de release.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    biblioteca_digital_lib::run();
}
