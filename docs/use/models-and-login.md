# Models, providers and login

<!-- sources: README.md "Install", "API keys", "Use" (`,model`/`,effort` bullet), "First use"; docs/providers.md "Log in with an API key", "Keep the key out of the environment of efrd", "Change the provider", "Claude models", "The reviewer"; docs/config.md [model], [openai], [anthropic]; crates/efr-cli/src/cli.rs (login, logout); crates/efr-cli/src/commands/login.rs, login/key.rs, logout.rs, models.rs, status.rs, settings.rs; crates/efr-cli/src/error.rs (login_hint, MODEL_HINT); crates/efr-oauth-openai/src/lib.rs, login.rs, callback.rs; crates/efr-credentials/src/file_store.rs; crates/efr-daemon/src/providers.rs, catalog.rs -->

A provider is the service that runs the model. efrd talks to the model API directly.
It uses one provider for all new conversations, and `[model] provider` in
`config.toml` sets it:

| Provider | Models | Login |
|---|---|---|
| `openai-subscription` (the default) | OpenAI models on your ChatGPT plan | `efr login openai` in a browser |
| `openai-api` | OpenAI models, billed to an OpenAI API key | `efr login openai-api` with a key |
| `anthropic-api` | Anthropic's Claude models, billed to an Anthropic API key | `efr login anthropic` with a key |

## Log in to the ChatGPT plan

```sh
efr login openai
```

efr prints a URL and waits:

```text
Open this URL in a browser to log in to OpenAI:

  https://...

Waiting for the browser to finish the login...
```

Open the URL in a browser on the same machine. The daemon waits for the browser on
`127.0.0.1` only, so nothing off the machine can reach it. With `EFR_OPEN_BROWSER=1`,
efr opens the URL itself. Ctrl+C stops the login. efrd keeps the login and refreshes
its token before the token expires.

To use a second ChatGPT plan, log in to it as one more account:

```sh
efr login openai --account b
```

The browser asks for a new sign-in. Sign in to the other ChatGPT account there. efr
refuses a login that comes back with the account of another login, and stores
nothing then. The account runs at once as `openai-subscription.b`, as an account of
an API key does (see "More than one key of a provider" below).

## Log in with an API key

Make a key in the Claude Console (Anthropic) or in the dashboard of the OpenAI
platform. Then give it to efr in one of three ways:

```sh
efr login anthropic                   # type the key at a prompt that does not show it
printenv ANTHROPIC_API_KEY | efr login anthropic
efr login anthropic --from-env        # read ANTHROPIC_API_KEY of this shell
```

`efr login openai-api` works the same, with `OPENAI_API_KEY` for `--from-env`.

- efr never takes a key as an argument. Other users can read the arguments of a
  process, and the shell keeps them in its history.
- efrd checks the key with one request that runs no model. When the API refuses the
  key, efr shows the message of the API and keeps nothing.
- `--no-check` keeps the key with no check, for a computer that is offline.
- efrd keeps the key in `secrets/` of its data root (`~/.local/share/efr/secrets/`
  by default), in a file that only you can read. The permission rules deny this
  directory to the tools of the agent.

When the login works, efr says so with the start and the last four characters of the
key, such as `logged in to anthropic-api with key sk-ant-...a1b2`. After
`efr login openai-api`, one more line says: `note: OpenAI bills the API key per token;
a ChatGPT plan does not cover it`.

### Keep keys out of the environment of efrd

Do not put an API key in the environment of the efrd service: not in
`~/.config/environment.d`, not with `systemctl --user set-environment` and not in the
unit file. efrd does not read a key there. But efrd gives its whole environment to
the hidden shells. In the `manual`, `cautious` and `full` modes, a command of the
agent can then read the key with `env`. Only the `auto` sandbox removes names such as
`*API_KEY*`. Use `efr login`.

### More than one key of a provider

You can keep more than one API key of a provider, for example a work key and a
personal key of Anthropic. The first key is the default account. Give each other key
an account name:

```sh
efr login anthropic --account work
```

The account runs at once as a provider of its own, `anthropic-api.work`, with its own
model list. `efr status` shows each account on a row of its own. efr refuses a key
that another account of the provider has already. To make the account the provider of
new conversations:

```sh
efr config set model.provider anthropic-api.work
```

A model that two accounts list goes to the provider of new conversations first. efr
never moves a turn to another account by itself, also when a key has no credits
left. To log out of an account, name it: `efr logout anthropic --account work`.

A login and a logout apply at once, with no restart of efrd. efrd sees a credential
file that you copy into place, replace or remove yourself at the next `efr status`,
`efr models` or Tab completion. A prompt that names an account with no login makes
efrd read the files again first, so a key that you just copied into place serves it.
A prompt on an account that is signed out says so and names its login, such as
`personal is signed out; log in with efr login anthropic --account personal`.

### Name your accounts

Give an account a name of your own in `config.toml`. The key is the provider id of
the account:

```toml
[accounts.labels]
"anthropic-api.work" = "Work"
openai-subscription = "Home plan"
```

`efr models` shows the label after the kind of the account, and the phone shows it in
place of the id. `efr status` shows the id. efr also lists an account that this
table names while it has no login, as signed out, so you see that you can log in to
it. A label has 1 to 40 characters. efrd reads the change at once.

## Change the provider

A login does not change the provider of new conversations. But after a login,
`efr models` lists the models of the new provider too, and a turn on a model that only
it lists goes to it: `,model claude-opus-5-5` is enough. To make it the provider of new
conversations:

```sh
efr config set model.provider anthropic-api
```

efrd applies the change from the next turn, with no restart. A `[model] name` of the
other company runs on a provider of that company when you are logged in to one. If
not, every prompt that names no model fails: change `[model] name`, or remove it.
`efr config check` warns about such a name.

A terminal that chose a model with `,model` keeps that choice. Choose a model of the
new provider, or clear the choice with `,model default`.

## Check the login

`efr status` shows each account with its login, in the order of the model list. An
account has the name that `,model` takes, such as `work`, and its kind in words:
`Claude API`, `ChatGPT plan` or `OpenAI API`. The default account of a kind has no
name (`,model` takes it as `anthropic`, `openai` or `openai-api`). `active` marks the
account of new conversations, and it comes first. The accounts stand in groups by
kind, so a signed-out account stands inside its kind. In a kind, the active account
comes first, then the default account of the kind. `efr models` and the model sheet of
the phone app use the same order. Under each account with a login, its limits stand 2
columns in:

```text
accounts    work      Claude API    logged in · key sk-ant-…a1b2 · active
            personal  Claude API    signed out · efr login anthropic --account personal
                      ChatGPT plan  logged in · token expires in 6d 6h
              5-hour     92%  resets 14:20
              weekly     41%  resets Mon 09:00
            b         ChatGPT plan  logged in · token expires in 12d
              5-hour    100%  reached · resets 14:20 · 12m ago
              weekly     63%  resets Mon 09:00
                      OpenAI API    logged in · key sk-…9f2Q
              requests  reached · resets 14:03
models      work: from the backend, fetched 5m ago · b: from the cache, fetched 2h 5m ago
```

Only what needs your care has a colour. `signed out` marks an account with no login,
with the command that logs in again. When the provider refused a key, the row says
when, such as `refused 5m ago`. The mark goes away when a request with the key works
again, or after a new login. When the active provider has no login, `efr status` also
says how to log in, such as `log in with: efr login anthropic`. The `models` row says
where the model list of each account came from.

### The limits of an account

efr learns the limits of an account from the answers of its provider, so a value is
as old as the last call of that account. A ChatGPT plan tells its usage windows, such
as the 5-hour and the weekly window: each row has the window, how full it is and when
it resets. An API key shows a limit only when a call hit it, such as `requests
reached`. Only the number has a colour: from 80 % in the warning colour, at 100 % in
the error colour with the word `reached`. Without colour, the number is bold from 80
%. A value older than 5 minutes says its age once, such as `12m ago`. A reached limit
goes away after its reset. A signed-out account shows no limits. On a narrow screen,
the key, the token and the login command go, and the age gets a row of its own.

While a turn runs, the status row shows the fullest window of its account from 90 %,
such as `5-hour 92%`, in the warning colour after the scope. Under 90 % it shows
nothing.

## Log out

```sh
efr logout anthropic
```

efrd deletes the stored login. An API key stays valid at its provider: revoke it in
the Claude Console or in the dashboard of the OpenAI platform. When you log out of the
active provider, efr warns that its turns fail until you log in again.

## Choose a model

`,model` and `,effort` work as `,mode` does. They set the model and the reasoning
effort for the prompts of this terminal only:

```text
,model gpt-5.4      # this terminal uses gpt-5.4
,effort high        # and the effort high
,model              # show the model, where it comes from, and the choices
,model default      # the config decides again
```

efr keeps a value only when the daemon accepts it. Otherwise efr lists the choices.
Tab completes the models and the efforts of the model. With more than one account,
Tab also completes each model with its account, such as `b/gpt-6.1-sol`.

When two accounts list the same model, name the account before the model:

```text
,model work/claude-opus-5-5     # the work key of Anthropic
,model b/gpt-5.5                # the second ChatGPT plan
```

The part before `/` is the account's name, or a provider id such as
`anthropic-api.work`, or a kind such as `anthropic` or `openai`. A conversation keeps
the account of its pick: its next prompts without a model stay on it. The permission
mode follows the same rule: the newest pick holds until a prompt picks another. Only a
terminal sets it. A prompt that names no mode runs a pick of `full` as `auto`
([Permission modes](modes.md#the-mode-of-a-conversation)). A model without `/` goes
to the first provider with a login that lists it. The status row of a running
turn and `efr history` name the model in the same form. They name the default account
of a kind only while two or more accounts list the model, such as `openai/gpt-6.1-sol`
when `b` lists it too; else the model is bare. `efr send` and `efr new` take
`--model` and `--effort` for one prompt. `EFR_MODEL` and `EFR_EFFORT` give a new shell
its first values.

To set the default for every terminal, set `[model] name` and `[model] effort`:

```sh
efr config set model.name gpt-5.4
```

The next turn uses the new value, with no restart. `[openai] effort` and `[anthropic]
effort` set the effort for the models of one company, in place of `[model] effort`.
A model that does not take the effort of the config uses its own default effort, so a
switch to a model of the other company never fails for it. An effort that you choose
with `,effort` must be one that the model takes.

### List the models

`efr models` lists the models by account, in the form that `,model` takes them. The
head of each account names its kind, its label from `[accounts.labels]` when it has
one, and where its list came from. `*` marks the default. Each row shows the context
window and the efforts of the model, with the default effort of the model underlined:

```text
work · Claude API · from the backend, fetched 5m ago
* claude-opus-5-5    200k            efforts low medium high
  claude-sonnet-5    200k            efforts low medium high
  claude-haiku-4-5   200k            no efforts

b · ChatGPT plan · from the cache, fetched 2h 5m ago
  gpt-5.5            272k (up to 872k)  efforts minimal low medium high xhigh

* the default · underlined: the default effort · ,model work/claude-sonnet-5 picks one
```

The marks are bold, in the accent colour. The window and the efforts are muted; the
default effort is underlined in the text colour.

When this terminal has a `,model` pick, a second mark column shows: `+` marks the
model of the pick. A model that is the default and the pick shows `*+`. The legend
then has two rows:

```text
work · Claude API · from the backend, fetched 5m ago
*  claude-opus-5-5    200k            efforts low medium high
 + claude-sonnet-5    200k            efforts low medium high

* the default of config.toml · + this terminal (,model) · underlined: the default effort
,model work/claude-sonnet-5 picks one · ,model default clears the choice
```

The plugin tells `efr` the pick of the terminal in `EFR_TERMINAL_MODEL`, while the pick
is set. A pick with an account, such as `work/claude-sonnet-5`, marks the row of that
account. A bare id marks the first account that lists it. With no pick, `efr models`
shows no `+` column and the legend of one row.

An account that is signed out keeps its head with `signed out`, and its rows are dim.
It stands inside its kind, in the order of `efr status`. `efr models --names` prints only what `,model` takes, one on each line: the ids, and
with more than one account each model with its account.

### Where the list comes from

- **OpenAI.** The subscription's list comes from its backend. efrd starts with the
  list of its last fetch. If there is none, it starts with a table built into efr. For `openai-api`, the
  `/v1/models` list of your key cuts that table down to the models that the key can
  use. The default is the model with the best priority in the list. `[openai] models`
  adds a model that the list does not hold yet.
- **Claude.** efr has no built-in list of Claude models. The models, their windows and
  their efforts come from the model list of the API. The default model is
  `claude-opus-5-5` when the API lists it, with the effort `medium`. Before the first
  list, only the first prompt after a start or a login waits for a fetch, for at most
  10 seconds. When that fetch fails, a prompt fails at once with the reason, and efrd
  tries again in the background. `[anthropic] models` adds
  a model, or lowers the window of a listed model.

efrd fetches the list at start, after each login and then every hour. A failed fetch
keeps the list that efrd has and tries again sooner. A new list applies from the next
turn.

A change of the model during a conversation makes the whole prompt cache miss. See
[Providers](../providers.md#the-prompt-cache).

## The reviewer costs requests

In `auto`, a reviewer model decides each action that leaves the sandbox. It is the
reviewer model of your provider: `gpt-6-luna` for OpenAI or `claude-sonnet-5-5` for
Claude. `classifier.model` picks another one. Each review is one more request to your
provider. With an API key you pay for it per token. With a subscription it counts
against the limits of your plan. A review is small: it sends only the facts of one
action and your messages. [Providers](../providers.md#the-reviewer) tells more.

## When a prompt fails

- **An account at its limit.** The ChatGPT plan reached its usage limit, a key has no
  credit left, a key reached its spend limit, or the provider answered "too many
  requests" until efr stopped trying. The turn stops. efr names the limit, the time
  of the reset when the provider tells it (not for credit and not for "too many
  requests", whose wait is only some seconds), and the other accounts that serve the
  same model: each one with a login, and each signed-out one that `[accounts]` names,
  with its login command. A full account is named only when its reset comes first. efr
  never switches by itself: switch with `,model <account>/<model>`. Each command
  stands alone on its row, so a triple click copies it:

  ```text
  ✗ failed  2m 10s
    the ChatGPT plan reached its usage limit. It resets at 14:20.
    gpt-6.1-sol also runs on b:
    ,model b/gpt-6.1-sol
  ```

  With no other account, one muted line says `no other account runs gpt-5.5`. When
  each other account of the model is full until after the stopped one, one muted line
  says when the first of them has room again, such as `no other account has room for
  gpt-6.1-sol before 16:05`. The phone app says the same. A
  signed-out account gets one muted line with its login, such as `personal is signed
  out: efr login anthropic --account personal`. `efr history` keeps the reason on the
  row of the failure, such as `✗ failed  2m 10s  the ChatGPT plan reached its usage
  limit (resets 14:20)`, but not the offer: after a switch or a reset it is old.
- **`unauthorized`.** The provider of `[model]` has no login, or it refused the key.
  efr says how to log in, such as `efr login openai`. A key can expire, such as a
  Console key with an expiry date. Make a new key and log in again.
- **The backend refuses the model.** Which models the ChatGPT backend accepts from efr
  is known only after the first real request. efr names the fix: `,model <model>` for
  this terminal, or `name` under `[model]` in `config.toml`, which the daemon reloads
  with no restart.
- **The backend refuses the client.** The error shows the backend's message.
  `[openai] originator` changes the name that efr sends (`efr` by default). This key
  needs `systemctl --user restart efrd`.
- **A Claude key that is not scoped to one workspace.** The API refuses each request
  with a 400 that names `anthropic-workspace-id`. Make a key that is scoped to one
  workspace, or set `[anthropic] workspace_id` and restart efrd.
- **No daemon.** `efr` exits with 3 and says to run `systemctl --user start efrd`.

## See also

- [Providers](../providers.md): the Claude settings, the workspace id and the prompt
  cache.
- [config.toml reference](../config.md#model): the `[model]`, `[openai]` and
  `[anthropic]` keys.
