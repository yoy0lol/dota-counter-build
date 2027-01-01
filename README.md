# Dota Counter Build

A small Windows app that suggests a Dota 2 build for your hero against the enemy lineup. Pick your hero and up to five enemies, and it shows:

- a build order, from starting items to late game, with typical timings
- items that winners buy more, or less, against those enemies, and which enemy is the reason
- neutral items: the best artifact and enchantment for each tier
- skill order and talents
- recent games of your hero against that lineup, where you choose which enemies must be in the game

## Install

1. Download the `-setup.exe` file from the [latest release](https://github.com/yoy0lol/dota-counter-build/releases/latest) and run it. The installer isn't code signed, so Windows may show a SmartScreen warning.
2. Get a free token from [stratz.com/api](https://stratz.com/api) by logging in with Steam, and paste it into the app.

## Load your game by itself

1. Click **Connect Dota** in the app. It adds `gamestate_integration_counter_build.cfg` to Dota's `cfg/gamestate_integration` folder.
2. In Steam, right-click Dota 2, open Properties and put `-gamestateintegration` in Launch Options.
3. Restart Dota.

Your hero loads once you've picked. Dota doesn't share enemy picks, so each enemy fills in after your team has seen them on the map, and you can add them by hand sooner. To turn this off, delete the settings file.

## My games

**My games** lists your own last 100 games with the result, score, enemies and items, plus your win and loss count. **Find similar** under a game finds Immortal wins with your hero against the enemies you choose from it. It uses Valve's Dota API because STRATZ doesn't have every game. It needs a free [Steam Web API key](https://steamcommunity.com/dev/apikey), and Expose Public Match Data turned on in Dota's settings.

## Midway of Madness

**Midway of Madness** covers the co-op event: heroes ranked by win rate, and for each one a six-item winning build, backups, weaker popular items, the best items each round, perks, souvenirs, augments, skill order and best teammates. Click any item to see what it's made of, and tick the heroes you've completed a run with. It uses the same Steam key as My games. The first time you open it, it downloads about five days of recent runs, which takes around ten minutes, and builds appear while it loads.

Items are compared only among runs that reached the end, and against players with about the same gold, because rich runs win more whatever they buy. In a test on unseen runs, players who had four of the six suggested items won 80% of runs that reached the end, against 61% with one. Against equally rich players the gap was about 9 points. Some slots are close calls, and items there can change as new runs come in. Builds are a pattern in past runs, not proof that an item causes the win. Valve's data has no difficulty, souvenirs, augments or purchase times, so the other sections come from elsewhere:

- **Best items each round** counts what winning runs bought at each shop visit, in runs parsed by [OpenDota](https://www.opendota.com). It's a snapshot that ships with the app, and the page shows its dates. `tools/rounds.py` makes it. Picks are compared with players of the same hero who had similar gold. On unseen runs, buyers of the first pick won about 3 points more often, so it's a small edge.
- **Souvenirs and augments** are results from [midwaystats.com](https://midwaystats.com), refreshed when they're over 12 hours old. They cover runs of 30 minutes or more. Small samples are pulled toward the hero's usual win rate. Their icons come from Dota's own files.
- **Perks** are a guide, not results. No public data records which perks a run had, so the order is worked out from what each perk does and whether the hero wins with attacks or spells.

## Neutral items

Artifacts come from the same Immortal wins as the build. STRATZ doesn't record enchantments, so those come from winning teams in professional games of the last four weeks, from [OpenDota](https://www.opendota.com). Few pro games feature any one hero, so they lean on heroes with the same main attribute and a similar income. The percentages show what winners picked, not a win rate, and each game only offers a few of the options.

## Match data

The first download of match data takes several minutes. After that it refreshes daily, and the app updates itself.

## How it works

The app downloads recent winning games for every hero from [STRATZ](https://stratz.com) and uses only those with an Immortal average rank. An exact five-hero lineup almost never repeats, so it measures how each enemy hero shifts each item's purchase rate, then combines the five. Small samples are pulled toward what all heroes in that role buy against the same enemy.

It shows what winners bought, not item win rates. In a backtest on unseen games, adjusting for enemies predicted items about 1.3% better (log loss) than a hero's usual rates, so treat it as a nudge.

Live games come through Game State Integration, Dota's own feature for sending data to other programs. The app doesn't read Dota's memory or change the game. It listens on port 47424 on this PC only. Your STRATZ token and Steam key are stored in plain text in the app's local data folder. The token is only sent to STRATZ and the key only to Valve.

## Develop

Needs [Rust](https://rustup.rs), the Microsoft C++ Build Tools and Node.

```
npm install
npx tauri dev
```

To release, change the version in `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`, then push a matching tag such as `v0.2.0`.

Not affiliated with Valve or STRATZ. Dota 2 is a trademark of Valve Corporation.
