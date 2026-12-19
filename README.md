# Runway

A desktop budget tracker for Windows and Linux. Tell it your monthly take-home
pay, log what you spend, and it shows how much you can still spend today, warns
you when spending runs ahead of the month, and suggests where to cut back.

Built with [Tauri 2](https://tauri.app) (desktop shell) and
[Dioxus 0.7](https://dioxuslabs.com) (UI, compiled to WebAssembly).


## Accounts, sync and AI (Supabase)

Runway needs a sign-in: Google, Facebook, Discord, or email and password. Your
data syncs to your account, so every device you sign in on sees the same
budget. Sign-ins with the same email address share one account. Signing out
removes the data from that device, but it stays in your account.

Everything lives in one Supabase project (URL and publishable key are in
`src-tauri/src/supabase.rs`). The publishable key is public by design. To
point a build at another project, set `SUPABASE_URL` and
`SUPABASE_PUBLISHABLE_KEY` when building.

- **Data:** table `user_data` (one row per account), created by
  `supabase/migrations/`. Row-level security lets each account reach only its own row.
- **AI:** the Edge Function `supabase/functions/ai-review` holds the OpenAI key,
  and only answers accounts whose email is in `ALLOWED_EMAILS`.

Setup, using the Supabase CLI (`npx supabase`):

```sh
npx supabase login
npx supabase db push --remote=<project-ref>
npx supabase functions deploy ai-review --no-verify-jwt --remote=<project-ref>
npx supabase secrets set OPENAI_API_KEY=sk-... ALLOWED_EMAILS=you@example.com
# optional: OPENAI_MODEL=...
```

Then make two changes in the Supabase dashboard. Don't use
`supabase config push`: provider secrets aren't in `supabase/config.jsonc`,
and a push could switch sign-in providers off.

1. **Authentication → URL Configuration → Redirect URLs:** add
   `http://127.0.0.1:*/auth/callback` (desktop) and
   `app.runway.budget://auth/callback` (Android).
2. **Authentication → Emails:** leave "Confirm signup" and "Reset password" at
   Supabase's defaults (both need `{{ .ConfirmationURL }}`; changing templates
   needs a custom SMTP server anyway). New accounts confirm by opening the link
   (the browser may then show an error page; the account is confirmed anyway)
   and then sign in. For a password reset, Runway asks for the new password
   first and emails a link. Opening it on the same device brings you back into
   Runway, signed in with the new password. The link has to be opened on that
   device, and Supabase's built-in mailer sends only a few emails an hour.

Google, Facebook and Discord sign-in are turned on under Authentication →
Providers, using each provider's client ID and secret. In each provider's
console, set the redirect URL to
`https://<project-ref>.supabase.co/auth/v1/callback`. The Facebook app can
stay in development mode as long as you are its admin or a tester.
