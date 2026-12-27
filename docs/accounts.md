# Accounts: Microsoft, LittleSkin and offline

The launcher's Accounts settings keeps three kinds of account. The selected one plays.

- **Microsoft** (Mojang services): the device-code sign-in in [microsoft-account.md](microsoft-account.md).
  A Microsoft account must own Minecraft: Java Edition to play through the Microsoft owner gate and,
  as before, to authorize downloading Mojang's files.
- **LittleSkin / Yggdrasil**: an external Yggdrasil-compatible account service. The default API root is
  `https://littleskin.cn/api/yggdrasil`; another HTTPS root can be entered. Sign in with the LittleSkin
  email or character name and password; the launcher asks the service for its characters, lets the
  player choose one, and keeps only the returned access token and client token in the keychain (or the
  encrypted secrets file where there is no keychain). The password is never stored, logged, or passed
  on a command line. The account server's `skinDomains` and `signaturePublickey` metadata limit and
  verify the texture URLs the account may use.
- **Offline**: a name with no authentication. Its UUID is vanilla's `OfflinePlayer:<name>` UUID, so
  single-player worlds made by an offline name keep their player data. Offline accounts can play
  single-player, LAN worlds and offline-mode servers, cannot join online-mode servers, and cannot
  download Mojang's files. A name cannot be renamed: add a new account to change it.

## Session handoff

The launcher writes a short-lived `--session-file` for a signed-in account. A Microsoft session keeps
its old JSON (`user_type: "msa"`). A LittleSkin session is:

```json
{"name": "Alex", "uuid": "069a79f444e94726a5befca90e38aaf5", "access_token": "…",
 "user_type": "yggdrasil", "auth_server": "https://littleskin.cn/api/yggdrasil"}
```

The game uses that root for `join`, `hasJoined` (a LAN host) and its own profile textures, and never
sends the token to Mojang's services. An offline account has no session file; the launcher passes
`--name`. A game build too old for Yggdrasil sessions is refused by the launcher's Launch API check.
The session JSON contract is in [api/launch.md](api/launch.md).

## What Yggdrasil accounts do not have

Mojang account properties and ban notices, chat-signing key pairs, Realms, Friends, Horizon cosmetics
and Mojang abuse reporting are Microsoft-only. A LittleSkin client joins servers configured for
LittleSkin/Yggdrasil (for example with authlib-injector); it cannot join a Mojang online-mode server.
Servers that enforce secure chat will disable chat for an account without a Mojang key pair. A LAN
host signed in with a LittleSkin account verifies guests with the same Yggdrasil service; everyone on
that LAN world must use that provider. Horizon's own dedicated server still verifies Microsoft
accounts only.

## Status, refresh and sign-out

`account list` and the window show each provider's status. LittleSkin tokens are validated at Play
and can be refreshed with `account refresh`; a definitive refusal marks the account "Sign in again",
while a network failure keeps the token and retries. The Yggdrasil API root is stored with the token,
so editing `accounts.json` cannot redirect an existing token to another server. Signing out deletes
the keychain/encrypted item (best-effort invalidating a LittleSkin token first) and removes the
account. Offline accounts have nothing to sign out of beyond the entry.

## Limits

- LittleSkin's traditional Yggdrasil password API is used. OAuth device-code sign-in (which needs a
  LittleSkin-registered and allowlisted client) is not part of this change; accounts that require a
  different sign-in method may be refused with a clear error.
- Java instances remain Microsoft-account-only. Offline and LittleSkin accounts play Horizon instances.
- Horizon's dedicated server (`horizon-server`) does not verify Yggdrasil accounts yet; it continues
  to accept Microsoft accounts in online mode and anyone in offline mode.
