# porthmos-ui

A theme and widget kit for [iced](https://iced.rs) desktop apps: dense, square-cornered and keyboard-friendly.
It gives you colour roles, spacing and text sizes, buttons, cards, tables, line charts, page templates, and the shared
states of a page (loading, empty, error, unreachable, warning, notice). It was made for the Porthmos app.

It is opinionated. For a loose set of extra widgets, see [`iced_aw`](https://crates.io/crates/iced_aw).

## Supported iced version

**iced 0.14.** iced types appear in most signatures, so moving to a newer iced is a breaking release of this
crate. The minimum Rust version is 1.90.

## Use

The app supplies the colours, as one `Palette` value per theme.

```rust,no_run
use iced::{Element, Theme};
use porthmos_ui::{Palette, state};

fn view(palette: &Palette) -> Element<'_, ()> {
    let empty = state::State::new(state::Kind::Empty, "No tunnels yet")
        .line("A tunnel forwards a port through a connection.")
        .primary(state::Action::primary("New tunnel", Some(())));
    state::page(empty, palette)
}

fn my_palette() -> Palette {
    todo!("your colours; examples/gallery.rs has a full set")
}

fn update(_palette: &mut Palette, _message: ()) {}

fn theme(palette: &Palette) -> Theme {
    palette.iced_theme_named("My app")
}

fn main() -> iced::Result {
    // `my_palette` is yours: one `Palette` value with your colours.
    let mut app = iced::application(my_palette, update, view).theme(theme).default_font(porthmos_ui::SANS);
    // Needs the default `fonts` feature.
    for font in porthmos_ui::fonts() {
        app = app.font(font);
    }
    app.run()
}
```

`cargo run --example gallery` in the repository shows every component.

## Fonts

The default `fonts` feature embeds IBM Plex Sans and Mono (about 1.3 MB) and provides `fonts()`.
With `default-features = false` nothing is embedded: load IBM Plex yourself, or iced falls back to another
font. `set_mono_fonts` picks other monospace fonts for terminals and code; it can be set once per process.

## License

The code is licensed under either of [Apache License, Version 2.0](https://github.com/Tolmon/porthmos/blob/development/crates/libs/ui/LICENSE-APACHE) or [MIT license](https://github.com/Tolmon/porthmos/blob/development/crates/libs/ui/LICENSE-MIT) at your option. Versions released earlier under MIT alone stay MIT; the dual licence covers new versions.
The bundled IBM Plex fonts are under the SIL Open Font License 1.1,
see [fonts/OFL.txt](https://github.com/Tolmon/porthmos/blob/development/crates/libs/ui/fonts/OFL.txt).
