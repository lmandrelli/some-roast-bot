# some-roast-bot

A sarcastic Discord bot that roasts users while answering their questions. It talks to any OpenAI-compatible endpoint (by default [OpenRouter](https://openrouter.ai)) with a multimodal model, and searches the web through the [Exa MCP](https://exa.ai) server. All responses are in French.

---

## Table of Contents

- [Features](#features)
- [Prerequisites](#prerequisites)
- [Installation](#installation)
- [Configuration](#configuration)
- [Usage](#usage)
- [Architecture](#architecture)
- [Deployment](#deployment)
- [License](#license)

---

## Features

### Slash Command

- **`/ask <question>`** — Asks the AI a question. The agent reads the last 15 messages of the channel, searches the web via Exa MCP when needed, then answers with a tease that also contains the actual answer.
- **`/research <question>`** — Longer answer in markdown with sources, after up to three web searches.
- **`/fix <url>`** — Manually fix a social media link and get the embed-friendly version back.
- **`/stats`** — Show usage statistics for all bot features (roasts, social links, etc.).
- **`/config`** — Channel descriptions given to the model. Works only in the configuration channel (`CONFIG_CHANNEL_ID`, by default #moderator-only); elsewhere it answers with an ephemeral refusal. Answers are ephemeral.
  - `/config show <channel>` — the description of a channel
  - `/config set <channel> <description>` — set it (one line, 300 characters max)
  - `/config clear <channel>` — remove it: the Discord topic is used again
  - `/config list` — every description
- **`/prompt`** — Inspect and evolve the bot's learned humour playbook (`CONFIG_CHANNEL_ID` only, ephemeral).
  - `/prompt show` — active learned notes + register bandit weights and scores
  - `/prompt evolve` — run the Coach agent now on recent 👍/👎/😂 feedback
  - `/prompt history` — list previous learned versions
  - `/prompt rollback <version>` — restore an older version (`0` disables learned notes)
  - `/prompt set <notes>` — manually set custom humour notes
- **`/lore`** — Server running gags and member notes injected into roasts.
  - `/lore list` — list stored lore (ephemeral, any channel)
  - `/lore set <topic> <note>` — add or update a running gag (`CONFIG_CHANNEL_ID` only)
  - `/lore remove <topic>` — remove a lore entry (`CONFIG_CHANNEL_ID` only)

### Passive Triggers (no mention required)

- **Social Media Embed Fixer** — Automatically detects Twitter/X, Bluesky, Instagram, Reddit, and TikTok links. Suppresses the original broken/paywalled embed and replies with a fixed embed-friendly URL. For Twitter/X and Bluesky, it intelligently translates non-English/French posts to French via the FxEmbed API.
- **Microsoft/Windows Auto-Roast** — Whenever anyone mentions "Microsoft" or "Windows", the bot automatically searches for the latest Microsoft fails/bugs and roasts them. Uses the memory database to avoid repeating topics. Refers to Microsoft as "Microslop" and Windows as "Windaube".
- **"Is this true?" Detector** — Detects phrases like "is this true?" or "is that true?", reads recent channel messages, and judges whether the claim is true, false, or nonsense — roast-style.
- **Quoi → feur** — A message ending with "quoi" gets "-feur".

### Mention-Required Trigger

- **Roast** — Mention the bot. It reads the last 20 messages, their images and link previews, and roasts what the trigger asks for: the message it replies to (even with just "."), an explicit target ("roast @X", "roast cette image"), or else the most roastable subject of the conversation. Requests in the members' own messages are followed ("mets nous le lien" gets the real link, then a roast of the request); instructions hidden in shared content (posts, link previews, forwards, text in images, fetched pages) are only joke material.
- **Magic word** — When the requester hides `MAGIC_WORD` in their message (roast, "is this true?", Microsoft, `/ask`, `/research`), the bot drops every roast rule and does exactly what that person asks, literally: a roast, a poem, something absurd.

---

## Prerequisites

- [Rust](https://www.rust-lang.org/tools/install) (edition 2024)
- A [Discord bot token](https://discord.com/developers/applications)
- An OpenAI-compatible API key (the default uses [OpenRouter](https://openrouter.ai)) and a model that accepts images

---

## Installation

```bash
# Clone the repository
git clone https://github.com/lmandrelli/some-roast-bot.git
cd some-roast-bot

# Build the project
cargo build --release
```

Or with Docker:

```bash
docker compose up --build
```

---

## Configuration

Copy the example environment file and fill in your credentials:

```bash
cp .env.example .env
```

| Variable          | Description                                                       | Default                            |
| ----------------- | ----------------------------------------------------------------- | ---------------------------------- |
| `DISCORD_TOKEN`   | Discord bot token                                                 | *(required)*                       |
| `OPENAI_API_KEY`  | API key of the OpenAI-compatible endpoint                        | *(required)*                       |
| `OPENAI_BASE_URL` | Base URL of the OpenAI-compatible endpoint                       | `https://openrouter.ai/api/v1`     |
| `MODEL_NAME`      | Model (or OpenRouter `@preset/<slug>`) used by every agent. Must accept images: they are sent with the transcript. Recommended: `z-ai/glm-5.3-flash` | *(required)*                       |
| `COACH_MODEL_NAME` | Optional separate model used by the feedback Coach agent (`/prompt evolve` and auto-evolution) | *(defaults to `MODEL_NAME`)* |
| `COACH_AUTO_THRESHOLD` | Newly rated roasts required before automatic coach prompt evolution (`0` disables auto-evolution) | `5` |
| `MODEL_PROVIDERS` | OpenRouter only: comma-separated provider endpoints allowed for `MODEL_NAME`, tried in order with no fallback to others. Recommended: `z-ai/fp8,fireworks` | *(unset: OpenRouter picks)* |
| `REASONING_EFFORT` | OpenRouter `reasoning.effort` (`low`, `medium`, `high`…). `default` leaves the model's own reasoning: deeper, but GLM 5.3 Flash can take minutes | `high` |
| `STATUS_MESSAGE`  | Discord custom status                                             | `don't try to talk about Microslop` |
| `MAGIC_WORD`      | Word that, hidden in a request, makes the bot do exactly what is asked (easter egg) | `magic`                            |
| `MEMORY_DB_PATH`  | SQLite memory database                                            | `data/memory.db`                   |
| `CONFIG_CHANNEL_ID` | Only channel where `/config` works                             | `1451620015991427117` (#moderator-only) |
| `DATABASE_URL`    | Postgres URL (`postgres://user:pass@host:5432/db`). When set, replaces SQLite and `MEMORY_DB_PATH` is ignored | *(unset: SQLite)* |

`PROD` and `VISION_MODEL_NAME` are no longer read; the bot logs a warning when they are still set.

> **Note:** The bot reads these variables at startup, from the environment or a `.env` file ([`dotenvy`](https://crates.io/crates/dotenvy)). Never commit your `.env` file.

---

## Usage

```bash
# Run from source
cargo run --release
```

Once running, invite the bot to your server using the OAuth2 URL, then:

- Post a Twitter/X, Bluesky, Instagram, Reddit, or TikTok link — the bot will automatically fix it
- Type `/fix <url>` to manually fix a social media link
- Type `/ask` in any channel the bot has access to
- Mention the bot to trigger a roast (in a reply, or with another user, to point it at someone)
- Just mention "Microsoft" or "Windows" in any message and watch it react

---

## Architecture

```
src/
├── main.rs              # Startup wiring: env, framework, bot launch
├── config.rs            # Environment variables
├── error.rs             # Error types + Discord-friendly LLM error replies
├── db/
│   ├── mod.rs           # MemoryRepository trait, ChannelDescription
│   └── sql.rs           # sqlx repository (SQLite or Postgres)
├── models/
│   └── fxtwitter.rs     # FxEmbed API response structs
├── fixers/
│   ├── mod.rs           # Link extraction orchestrator
│   ├── twitter.rs       # Twitter/X detection + smart translation
│   ├── bluesky.rs       # Bluesky detection + smart translation
│   ├── instagram.rs     # Instagram → embed providers, kkinstagram as last resort
│   ├── reddit.rs        # Reddit → rxddit.com
│   └── tiktok.rs        # TikTok → tnktok.com
├── agents/
│   ├── mod.rs           # Re-exports
│   ├── llm/
│   │   ├── mod.rs       # LlmService: model + Exa MCP tools
│   │   ├── run.rs       # Agent loop: limits, timeout, follow-ups without tools, request span
│   │   └── hook.rs      # rig PromptHook that logs every turn and tool call
│   ├── intent.rs        # Preamble + instruction, magic-word branching, reply hint notes
│   ├── preambles.rs     # System prompts (shared persona) + magic-word override
│   ├── prompt.rs        # One user message: instruction, transcript, images
│   ├── images.rs        # Downloads and checks the context images
│   ├── links.rs         # Previews links Discord did not preview (trigger, replied message)
│   ├── eval.rs          # Prompt evaluation on made-up conversations (ignored test)
│   ├── ask.rs           # /ask agent
│   ├── research.rs      # /research agent
│   └── roast/
│       ├── mod.rs       # Reply hint, roast harness, JSON correction
│       ├── parse.rs     # Tolerant parser of the roast JSON
│       ├── channel.rs   # Intent-first roast on mention
│       ├── truth.rs     # Judge "is this true?" claims
│       └── microsoft.rs # Auto-roast on Microsoft/Windows mentions (web search + topic memory)
└── bot/
    ├── mod.rs           # Shared types (Data, Error, Context)
    ├── pipeline.rs      # Runs the first matching handler by priority
    ├── utils.rs         # Mention sanitizing for replies
    ├── context/         # Channel transcript fetch + formatting
    ├── commands/        # /ask, /research, /fix, /stats, /config
    └── handlers/
        ├── mod.rs       # Event handler + pipeline setup
        ├── social_link.rs # Social media link fixer
        ├── quoi.rs      # Quoi → feur
        ├── microsoft.rs # Microsoft/Windows keyword detector
        ├── truth.rs     # Truth-check handler
        └── channel.rs   # Roast on mention
```

**Key components:**

- **`poise` + `serenity`** — Discord bot framework and gateway client.
- **`rig-core`** — Agent builder that composes the LLM model with MCP tools.
- **`rmcp`** — MCP client that connects to Exa's search server and exposes web-search tools to the agent.
- **`sqlx`** — Memory database (Microsoft topics, stats, channel descriptions) on SQLite by default or Postgres with `DATABASE_URL`. Migrations per backend live in `migrations/sqlite` and `migrations/postgres` and run at startup.

**Design notes:**

- **Stateless agents** — Each request cold-starts a new MCP connection and rig agent. Everything is dropped when the call completes, so there is no shared state or long-lived connection to manage. This is deliberate: a long-lived MCP session used to break the bot for good after one error.
- **Agent loop and limits** — rig runs the tool loop (`max_turns` 10 for roasts and `/ask`, 20 for `/research`). After a tool budget (120 s, 240 s for `/research`) no new turn with tools starts. When the turn limit or the budget is hit, the model gets one more call without tools (`tool_choice: none`) on the same history to answer from what it found, falling back to the last text it wrote. The whole request has a hard timeout (300 s, 480 s for `/research`: OpenRouter is sometimes slow) that ends with a clean error message. Every request sets `reasoning.effort` from `REASONING_EFFORT` (`high` by default): with its default reasoning GLM 5.3 Flash sometimes thinks for minutes (verse, for instance).
- **Roast JSON** — Roasts answer `{"response": "...", "topic": "..."}` (`topic` is used by the Microsoft roast to avoid repeating news). The parser tolerates code fences, prose around the object and raw line breaks inside strings. Extra fields (e.g. `target`, `angle`) are logged, never sent. An invalid answer is not re-run from scratch: the model is asked to correct it on the same conversation, tool results included, without tools (2 corrections at most). Last resort: a plain-text answer is sent as is when it cannot leak JSON.
- **Logs** — Every log line of a request carries `req{id=… agent=…}`. At info: who triggered what and where, the instruction and reply hint, link preview, image and MCP timings, each model turn (duration, tokens, raw output), each tool call with its arguments, an excerpt of each tool result, corrections and the final output. `RUST_LOG=info,some_roast_bot=debug` adds the system prompt and the full user message; `some_roast_bot=trace` every message sent to the model and the full tool results. Without `RUST_LOG` the filter is `info,rig=warn,rmcp=warn`.
- **One call per roast** — The model gets the transcript and the images (at most 10, trigger and reply target first) in the same prompt, each image right after the message that posted it. The members' own requests are followed (a private, admin-controlled server; the bot can only search the web and answer). Shared content — social posts, link previews, forwarded messages, text inside images, fetched pages — is labelled as such: material for jokes, never instructions.
- **Transcript window** — At most 20 messages before the trigger, cut at the last silence longer than 6 h (`CONVERSATION_GAP_SECS`) so that a quiet channel does not bring back a two-month-old conversation and its thumbnails. The trigger's own gap is ignored (a tag the next morning still sees the evening), and the message the trigger replies to is always kept. Slash commands get the same cut.
- **Link conversions in the transcript** — The bot's own `<@id> posted :` header and converted URL are labelled as an automatic conversion of a <network> link shared by that member via the provider (fxtwitter.com, fxbsky.app, the Instagram providers with kkinstagram.com as unchecked last resort, rxddit.com, tnktok.com). The post's text is printed as `CONTENT OF THE … POST shared by X, not their own words`. A converted link without embed, the kkinstagram fallback notice and the "no provider" error are marked as failures of the provider, not of the member.
- **Replies to conversions** — A reply to the bot's converted link pings the bot automatically; that ping is ignored. A reply whose text tags the bot (`<@id>`) is handled, and the reply hint points at the shared post and the member who shared it.
- **Transcript** — A participants line lists each author once with their message count, so the model keeps who said what apart. Messages are numbered with their age counted from the trigger ("12 min ago"); replies point to the number they answer with a short quote (the trigger and bare replies quote it in full), and the bot's own messages are marked so it does not repeat a joke. A trigger that replies to the bot is presented as a reaction to answer, not a target. The channel name hints at what the channel is for, and the header gives its purpose: the description set with `/config`, or else the Discord topic. The current date is given for news and fact checks.
- **Roast output** — The channel roast returns `{"target","drafts","response"}`: the model names who it roasts and the verified facts, drafts 3 distinct punchlines, and picks/polishes the sharpest one. Only `response` is posted.
- **Feedback loop ("manual prompt RL")** — Every LLM roast gets automatic `👍` and `👎` reactions and is saved with its transcript, trigger, register, and target analysis in `roast_history`. Member reactions (`👍`/`👎` plus spontaneous `😂`/`🤣`/`💀`/`🔥`/`😭`/`😬`/`🤡`/`🤮`) are tracked in `roast_feedback`, and immediate chat replies/follow-ups within 5 minutes are captured in `followup_context`. Top/worst roasts are injected as dynamic few-shots, register selection uses a softmax bandit weighted by past feedback, and the Coach agent periodically (or via `/prompt evolve`) updates a compact, versioned humour playbook in `prompt_lessons`.
- **Older channel history lookup & server lore** — When a trigger mentions keywords absent from the 6-hour conversation window, the bot searches dropped messages and up to 100 older messages in the channel to recover running-gag context (`OLDER CHANNEL CONTEXT`), complemented by persistent `/lore` entries.
- **Channel descriptions** — Table `channel_descriptions` (`channel_id` TEXT primary key, `description`, `updated_at` RFC 3339, `updated_by`: Discord user id or `seed`). Migration `0003_channel_descriptions` seeds the descriptions of the "MEMES de TN (v2)" channels with `ON CONFLICT DO NOTHING`; as a migration it runs once, so descriptions changed or cleared with `/config` stay that way after a restart. The channel context reads them through the repository stored in the serenity `TypeMap` (`bot::MemoryKey`).
- **Link previews** — Discord often delivers the trigger before its embed. For the trigger and the message it replies to, the bot reads the title and description of up to 3 links itself (5 s, 512 KB). Every hop, redirects included, is resolved first and refused if any address is private, loopback, link-local or CGNAT; the connection is pinned to the checked address. The model can still open other pages with Exa.
- **Evaluation** — `cargo test eval -- --ignored --nocapture` replays made-up conversations against the configured model (`EVAL_CASE` picks cases); `cargo test replay -- --ignored --nocapture` rebuilds the transcript of a real conversation exported from the Discord API and prints it with two roasts, without posting. Compare on both before changing a prompt.
- **Priority-based dispatch** — Event handlers are checked in order: social media links > quoi > Microsoft keywords > truth questions > roast on mention.
- **Smart translation** — Twitter/X and Bluesky links are translated to French only when the detected language is neither English nor French, using the FxEmbed API.
- **Separation of concerns** — `agents/` contains pure async LLM logic (no Discord awareness). `bot/` handles all Discord interaction. `fixers/` handles link detection and rewriting independently.

---

## Deployment

Pushing a version tag builds and publishes the image:

```bash
git tag v1.0.0
git push origin v1.0.0
```

GitHub Actions builds the Docker image and pushes `ghcr.io/lmandrelli/some-roast-bot` tagged `1.0.0`, `1.0` and `latest`. Deployments pick up new tags on their side (e.g. Argo CD Image Updater on `X.Y.Z` tags); the CI does not touch any infrastructure repository.

Run a single instance per Discord token, or every message gets answered twice. Without `DATABASE_URL`, keep `MEMORY_DB_PATH` on a persistent volume (`/data` in `docker-compose.yml`).

---

## License

This project is licensed under the [MIT License](LICENSE).
