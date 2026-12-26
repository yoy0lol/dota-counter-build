# Dota Counter Build

A small Windows app that suggests a Dota 2 build for your hero against the enemy lineup. Pick your hero and up to five enemies, and it shows:

- a build order, from starting items to late game, with typical timings
- items that winners buy more, or less, against those enemies, and which enemy is the reason
- skill order and talents
- the closest real games

## Install

1. Download the `-setup.exe` file from the [latest release](https://github.com/yoy0lol/dota-counter-build/releases/latest) and run it. The installer isn't code signed, so Windows may show a SmartScreen warning.
2. Get a free token from [stratz.com/api](https://stratz.com/api) by logging in with Steam, and paste it into the app.

The first download of match data takes several minutes. After that it refreshes daily, and the app updates itself.

## How it works

The app downloads recent high-rank winning games for every hero from [STRATZ](https://stratz.com). An exact five-hero lineup almost never repeats, so it measures how each enemy hero shifts each item's purchase rate, then combines the five. Small samples are pulled toward what all heroes in that role buy against the same enemy.

It shows what winners bought, not item win rates. In a backtest on unseen games, adjusting for enemies predicted items about 1.3% better (log loss) than a hero's usual rates, so treat it as a nudge.

It never touches the Dota 2 client. Your STRATZ token is stored in plain text in the app's local data folder and is only sent to STRATZ.

## Develop

Needs [Rust](https://rustup.rs), the Microsoft C++ Build Tools and Node.

```
npm install
npx tauri dev
```

To release, change the version in `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`, then push a matching tag such as `v0.2.0`.

Not affiliated with Valve or STRATZ. Dota 2 is a trademark of Valve Corporation.
