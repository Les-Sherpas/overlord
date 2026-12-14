# {{ T_ticket }}: why did Anthropic refuse {{ account }} with 429?

Policy: "we should NOT reach any Anthropic limits; if that happens send an agent to understand WHY our
requests are rejected. Remember that very OFTEN a 429 is NOT a threshold: Anthropic is hiding a token refusal behind
those 429."

## The episode

- Account: {{ account }}
- Kind: {{ kind }} ({{ kind_words }})
- First seen: {{ first }}; last seen: {{ last }}
- Sightings by source: {{ counts }}
{% if mac_unavailable %}- The mimic source is unavailable: the last three reads of mimic failed ({{ mac_why }}). Its
  requests and usage polls are missing from this episode.
{% endif %}
Samples (oldest first):

{{ samples }}

## Prove or disprove that this 429 is a quota threshold

Check credential refusals first: a revoked or narrowed scope, the wrong organization, an expired or rotated refresh
token, a client-id mismatch. Read the scopes and expiry from mimic's account store; never print a token.

Evidence to gather:

1. The 429's response body and every header: `request-id`, `anthropic-organization-id`, `retry-after`, the
   `anthropic-ratelimit-*` headers, the error type and message (a usage poll's samples above carry what mimic kept
   of them; an inference request's are in mimic's `/requests`).
2. The token's scope and expiry, and the last successful calls for this account.
3. mimic's logs around the 429.
4. One controlled read-only probe with the stored credential: one request, never a loop; record its status, headers
   and body.
5. When the body says `rate_limit_error`: whether the limit clears when the polling stops. mimic polls Anthropic's
   usage endpoint from the Mac, which Anthropic limits per IP.

Record which it is, with the evidence, as a note on this {{ t_ticket }} (`subject_note`): the credential refusal
(which), a polling limit, a real quota threshold (which window, with the usage numbers), or unknown and what is missing.
Never just "it was rate limited". Mail the {{ t_main_session }} in this thread only if it must decide something, with a
`QUESTION:` line; never the user.
