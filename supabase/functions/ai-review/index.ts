// AI assistant for Runway. The app sends the chat request it builds
// (`finance_core::ai::chat_request`); this function checks who is asking,
// sets the model, and forwards it to OpenAI with the key held here as a
// secret. OpenAI's reply goes back unchanged so the app can parse it.
//
// Secrets: OPENAI_API_KEY, ALLOWED_EMAILS (comma-separated), optional OPENAI_MODEL.
// Deploy: npx supabase functions deploy ai-review --no-verify-jwt
// (the function checks the caller's token itself).

import { createClient } from "jsr:@supabase/supabase-js@2";

const OPENAI_URL = "https://api.openai.com/v1/responses";
const DEFAULT_MODEL = "gpt-6.2-sol";

const corsHeaders = {
  "Access-Control-Allow-Origin": "*",
  "Access-Control-Allow-Headers": "authorization, apikey, content-type",
  "Access-Control-Allow-Methods": "POST, OPTIONS",
};

/** An error in OpenAI's shape, so the app shows `message` as is. */
function fail(status: number, message: string): Response {
  return new Response(JSON.stringify({ error: { message } }), {
    status,
    headers: { ...corsHeaders, "Content-Type": "application/json" },
  });
}

export function allowedEmails(list: string | undefined): string[] {
  return (list ?? "")
    .split(",")
    .map((e) => e.trim().toLowerCase())
    .filter((e) => e.length > 0);
}

export function isAllowed(email: string | undefined, list: string | undefined): boolean {
  return !!email && allowedEmails(list).includes(email.trim().toLowerCase());
}

/** The app's body with the model this project uses and nothing stored at OpenAI. */
export function prepareBody(body: Record<string, unknown>, model: string | undefined): Record<string, unknown> {
  return { ...body, model: model || DEFAULT_MODEL, store: false };
}

Deno.serve(async (req) => {
  if (req.method === "OPTIONS") return new Response(null, { status: 204, headers: corsHeaders });
  if (req.method !== "POST") return fail(405, "Use POST.");

  const token = (req.headers.get("Authorization") ?? "").replace(/^Bearer\s+/i, "");
  if (!token) return fail(401, "Sign in again to use AI review.");
  const supabase = createClient(Deno.env.get("SUPABASE_URL")!, Deno.env.get("SUPABASE_ANON_KEY")!);
  const { data, error } = await supabase.auth.getUser(token);
  if (error || !data.user) return fail(401, "Sign in again to use AI review.");
  if (!isAllowed(data.user.email, Deno.env.get("ALLOWED_EMAILS"))) {
    return fail(403, "This account isn't allowed to use AI review.");
  }

  let body: Record<string, unknown>;
  try {
    body = await req.json();
  } catch {
    return fail(400, "The review request was malformed.");
  }
  const key = Deno.env.get("OPENAI_API_KEY");
  if (!key) return fail(500, "AI review isn't set up on the server yet.");

  let reply: Response;
  try {
    reply = await fetch(OPENAI_URL, {
      method: "POST",
      headers: { Authorization: `Bearer ${key}`, "Content-Type": "application/json" },
      body: JSON.stringify(prepareBody(body, Deno.env.get("OPENAI_MODEL"))),
    });
  } catch {
    return fail(502, "Couldn't reach OpenAI. Try again.");
  }
  return new Response(await reply.text(), {
    status: reply.status,
    headers: { ...corsHeaders, "Content-Type": "application/json" },
  });
});
