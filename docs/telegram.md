# Set up Telegram alerts

[README](../README.md) · [Features](features.md) · [Why was an alert withheld?](operations.md#why-was-an-alert-withheld)

Telegram is optional with the private analyst on [Linux](getting-started.md#prediction-market-watch) or [Apple silicon](macos.md). Use the PATH line printed by the analyst installer. In a checkout, use `./edgeforager` instead. Create a profile with `edgeforager setup` first. Choose **Local only** during initial setup if you plan to pair a new bot. Use one of the following options for a single private Telegram chat.

## Pair a dedicated bot

1. In Telegram, open [@BotFather](https://t.me/BotFather). Send `/newbot` and follow the prompts. Keep the token private.
2. Send `/setjoingroups` to BotFather, select the new bot and disable group invitations. Leave this dedicated bot disconnected from webhooks and other clients.
3. Run `edgeforager alerts pair --qr` in a private terminal. Linux uses `systemd-ask-password`. macOS reads directly from your terminal with echo off. Enter the token only at the hidden prompt. Scan the private QR code with your phone, tap **Start**, then press Enter on the host within five minutes. If there is already a single OpenClaw owner, open the bot and tap **Start** directly. The terminal uses that owner without a QR code.
4. Enter the eight-digit Telegram code in that terminal within five minutes. Pairing replaces the previous destination and selects private reminders. Check **Profile settings → Alerts** for confirmation.

The QR option reads pending Telegram updates once to match the random Start link. It ignores unrelated messages. To avoid that lookup, tap **Start** and use `edgeforager alerts pair` with your numeric Telegram ID. Never share the QR code, link, token or verification code.

## Use an existing OpenClaw bot

Run `edgeforager setup --alerts-only` and select the existing Telegram connection. The default account must use `dmPolicy: "allowlist"`. The sole Telegram sender in `channels.telegram.allowFrom` must match the sole owner in `commands.ownerAllowFrom`. Any default-account override must agree. Group destinations are blocked. The shared bot keeps its existing command permissions.

## Verify delivery and choose when to receive alerts

Run `edgeforager alerts status` to check the configuration without showing the chat ID. Run `edgeforager alerts test` to **send one real test message**. Check the private chat on your phone. If delivery fails, confirm you tapped **Start** on the correct bot and check the [Telegram setup requirements](operations.md#private-telegram-alerts).

Start `edgeforager dashboard` and open [Profile settings → Alerts](http://127.0.0.1:18895/#/alerts). Choose **Immediate**, **Daily digest** or **Muted**. To save, run `edgeforager alerts code` on the host and paste the single-use code into **Owner approval** within five minutes. Only people you trust should have access to the host account.

![Telegram delivery options and private reminder preview with an example profile](telegram-alerts.png)

### Give each mandate a recognizable title

With **Immediate** selected, choose a mandate in **Phone preview**. Each message starts with its Telegram title, such as **Polymarket & Kalshi · EdgeForager** or **Market Insights · EdgeForager**. Previewing a message does not send it.

Custom mandates get a stable label such as **Watch 7A36B208**. To change it, enter a short public **Telegram title** such as **Energy & Finance**. Choose another mandate to edit more titles, then save them together with the owner code. Leave a field blank to restore its default. Each title must be distinct and can contain up to 40 letters, numbers, spaces, hyphens or ampersands. Built-in titles are fixed.

Telegram sees the title even in private reminders. Keep sensitive details out of it. Your local mandate name and research instructions are never copied into the title. Renaming a mandate preserves its Telegram label. A copy gets its own label. A daily digest combines markets under one shared heading.

### What each message contains

Immediate stock and futures alerts include the quote time, move from the reference close and price levels to check on a fresh quote. Base alerts identify the route and the two blocks checked. Private reminders omit these details.

Open **Activity** and select **Start research** if monitoring is off. **Profile settings → Alerts** shows delivery for each mandate. Watches with Telegram delivery share the paired chat. Market Insights defaults to dashboard alerts. Pausing or changing a mandate prevents its pending findings from triggering immediate alerts. Immediate trading reviews require a fresh, validated finding and default to a minimum score of 70 with a one-hour cooldown per market. The daily digest checks the previous 24 hours on the first watch cycle after 08:00 UTC and skips empty days. **Send a private reminder only** hides market details and counts. Telegram still sees the destination and timing.

[Prediction market price alerts](operations.md#prediction-market-price-alerts) check movement and liquidity independently of the analyst score and cooldown. Detailed alerts show Kalshi’s expected resolution time (or trading close if unavailable) and Polymarket’s resolution eligibility time in UTC. They can also include a related article or contract terms. The daily digest counts each qualifying contract once per venue. Private reminders omit market details and counts.

## Market Insights delivery

With a paired Telegram chat, select **Immediate** and check **Include Market Insights alerts** under **Profile settings → Alerts**. Save with the owner code. The watcher needs Node 24 or later on its path. This applies to all enabled Market Insights watches, including custom copies. The dashboard and Telegram treat additional USD crypto pairs as continuous markets and additional equity symbols as US stocks. Uncheck the option and save to stop these messages while keeping the dashboard running. The demo’s simulated readings never send messages.

With [mandate-guided Market Insights review](mandates.md#mandate-guided-market-insights-review), only confirmed AI alerts are eligible for delivery. Watch items and comparison rules stay on the dashboard. A missing or unavailable model suspends these messages until a fresh baseline has been established.

The first live scan establishes the baseline. Later scans check for new, recent groups using the same selection as the dashboard. Overlapping updates to an existing group stay on the dashboard. Messages respect private reminders and the quote age limit. Market Insights is excluded from daily digests.
