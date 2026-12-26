# Dota Counter Build

A small Windows app that suggests a Dota 2 build for your hero against the enemy lineup. Pick your hero and up to five enemies, and it shows:

- a build order, from starting items to late game, with typical timings
- items that winners buy more, or less, against those enemies, and which enemy is the reason
- skill order and talents
- the closest real games

## Install

1. Download the `-setup.exe` file from the [latest release](https://github.com/yoy0lol/dota-counter-build/releases/latest) and run it. The installer isn't code signed, so Windows may show a SmartScreen warning.
2. Get a free token from [stratz.com/api](https://stratz.com/api) by logging in with Steam, and paste it into the app.

## Load your game by itself

1. Click **Connect Dota** in the app. It adds `gamestate_integration_counter_build.cfg` to Dota's `cfg/gamestate_integration` folder.
2. In Steam, right-click Dota 2, open Properties and put `-gamestateintegration` in Launch Options.
3. Restart Dota.

Your hero loads once you've picked. Dota doesn't share enemy picks, so each enemy fills in after your team has seen them on the map, and you can add them by hand sooner. To turn this off, delete the settings file.

## Match data

The first download of match data takes several minutes. After that it refreshes daily, and the app updates itself.

## How it works

The app downloads recent high-rank winning games for every hero from [STRATZ](https://stratz.com). An exact five-hero lineup almost never repeats, so it measures how each enemy hero shifts each item's purchase rate, then combines the five. Small samples are pulled toward what all heroes in that role buy against the same enemy.

It shows what winners bought, not item win rates. In a backtest on unseen games, adjusting for enemies predicted items about 1.3% better (log loss) than a hero's usual rates, so treat it as a nudge.

Live games come through Game State Integration, Dota's own feature for sending data to other programs. The app doesn't read Dota's memory or change the game. It listens on port 47424 on this PC only. Your STRATZ token is stored in plain text in the app's local data folder and is only sent to STRATZ.

## Develop

Needs [Rust](https://rustup.rs), the Microsoft C++ Build Tools and Node.

```
npm install
npx tauri dev
```

To release, change the version in `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`, then push a matching tag such as `v0.2.0`.

Not affiliated with Valve or STRATZ. Dota 2 is a trademark of Valve Corporation.
