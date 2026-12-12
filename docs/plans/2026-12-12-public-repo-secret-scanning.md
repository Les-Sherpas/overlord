# GitHub secret scanning and push protection on the public Overlord repository

Two settings to turn on once the new public repository exists, as a repository admin. They complement the leak gate in
CI (`.woodpecker/linux-leaks.yaml`): gitleaks and the synthetic-data check judge a pull request, but a branch pushed to
a public repository is readable before any check runs. Push protection refuses the push itself.

Below, `<repo>` is the new repository's name under `Les-Sherpas`.

## 1. Secret scanning

What it does: GitHub scans every branch and its history for known credential formats and opens an alert under
Security → Secret scanning. On public repositories it runs for free ([About secret scanning][about]: "Public
repositories: Secret scanning runs automatically for free").

In the browser: the repository → Settings → "Security and quality" → Advanced Security → "Secret Protection" →
Enable.

## 2. Push protection

What it does: a push carrying a recognised secret is refused, with the file, line and secret type; whoever pushes can
bypass it only by giving a reason, and GitHub e-mails the repository admins and opens an alert
([Push protection][push]).

In the browser, same page: in the "Secret Protection" section, "Push protection" → Enable
([Enabling push protection for your repository][enable]).

## The same through the API

One request, as the account that administers the repository (`security_and_analysis` of
[Update a repository][api]):

```sh
GH_TOKEN=$(gh auth token -u <admin>) gh api -X PATCH repos/Les-Sherpas/<repo> --input - <<'JSON'
{"security_and_analysis": {
  "secret_scanning": {"status": "enabled"},
  "secret_scanning_push_protection": {"status": "enabled"}
}}
JSON
```

Check it took:

```sh
GH_TOKEN=$(gh auth token -u <admin>) gh api repos/Les-Sherpas/<repo> --jq .security_and_analysis
```

Both `secret_scanning.status` and `secret_scanning_push_protection.status` must read `enabled`.

## Optional, same page

- "Scan for non-provider patterns" (`secret_scanning_non_provider_patterns`): also flags private keys, connection
  strings and other secrets that belong to no provider. Noisier; [unverified] whether it is free on a public repository
  or needs a Secret Protection licence: if the toggle asks for a licence, leave it off.
- Leave delegated bypass off: with 11 collaborators, a reason given at bypass time and the alert e-mail are enough.

## Not covered here

The other settings the go-public audit lists for the new repository (Actions off, ruleset on `main`, private
vulnerability reporting, wiki and projects off) are in its section H.

[about]: https://docs.github.com/en/code-security/secret-scanning/introduction/about-secret-scanning
[push]: https://docs.github.com/en/code-security/concepts/secret-security/push-protection
[enable]: https://docs.github.com/en/code-security/secret-scanning/enabling-secret-scanning-features/enabling-push-protection-for-your-repository
[api]: https://docs.github.com/en/rest/repos/repos#update-a-repository
