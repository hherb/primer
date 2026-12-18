# The Primer — Pilot Test: Information for Parents & Guardians

Thank you for helping test the Primer, a Socratic learning companion for
children. Please read this before your child uses the app.

## What this test is
This is an early **test build** distributed to volunteer families. It is not a
finished product and is not offered on any app store. You are helping evaluate
how the Primer teaches — how it asks questions, checks understanding, and
encourages breaks.

## What data is handled, and where
- **Your child's conversations and learning history stay on the device.** The
  app stores them in the phone's private app storage. They are not uploaded to
  us and we do not collect them.
- **To generate each reply, the app sends a request to the AI provider you
  choose** (OpenAI or Anthropic), using the API key *you* provide. The AI keeps
  no memory between requests, so each request carries what it needs to answer
  well: your child's first name (as entered in Settings) and age, the recent
  part of the conversation (up to the last 20 messages), a short summary of
  earlier parts of the conversation, any earlier messages that relate to the
  current question, and words your child has met before that are due for
  gentle review. After each reply the app also sends the latest exchange,
  with a few messages before it, in three short background requests that
  judge how engaged your child is, which topics came up, and how well your
  child understood them. In a long conversation the app also, from time to
  time, sends the older messages to have them summarised. These requests travel over an encrypted (HTTPS)
  connection. The provider processes the text under **their** privacy terms
  and policies — please review the terms of whichever provider you pick.
- We (the Primer project) do **not** receive your child's conversations, name,
  age, or usage. There is no analytics or tracking in this build.
- The API key you enter is stored only in the app's private storage on that one
  device. It is never sent to us and is not embedded in the app.

## Your choices and control
- You set up the app and choose the AI provider. You can change or remove the
  key at any time in Settings.
- You can delete all local data by clearing the app's storage or uninstalling.
- Because conversation text goes to a third-party AI provider, please supervise
  early sessions and decide what is appropriate for your child to share. Avoid
  entering identifying details (full name, address, school) into the chat.

## No guarantees
This is experimental software. Replies come from a third-party AI model and may
occasionally be wrong or inappropriate despite the Primer's safeguards. Please
supervise and give us feedback.

## Consent
By setting up the app and letting your child use it, you agree to this test on
the terms above. Questions or withdrawal: contact the person who gave you this
build.
