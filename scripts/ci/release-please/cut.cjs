// The pinned release-please CLI cuts every pending release on a branch. Keep its discovery,
// release notes, and label handling, but authorize only the candidate belonging to this push.
async function cut() {
  const { Errors, GitHub, Manifest } = require("release-please");
  const { CI_REPO, GH_TOKEN, GITHUB_SHA, RELEASE_PR } = process.env;
  const [owner, repo] = CI_REPO.split("/");
  const github = await GitHub.create({ owner, repo, defaultBranch: "main", token: GH_TOKEN });
  const manifest = await Manifest.fromManifest(github, "main");
  const [tag, dryRun] = process.argv.slice(2);
  const number = Number(RELEASE_PR);
  const candidates = (await manifest.buildReleases()).filter(
    (release) =>
      release.pullRequest.number === number &&
      release.pullRequest.sha === GITHUB_SHA &&
      release.sha === GITHUB_SHA &&
      release.tag.toString() === tag,
  );
  if (candidates.length !== 1) {
    throw new Error(`expected one release ${tag} for PR #${number} at ${GITHUB_SHA}`);
  }
  if (dryRun === "--dry-run") {
    console.log(`would create ${tag} from PR #${number} at ${GITHUB_SHA}`);
    return;
  }
  const [release] = candidates;
  // createReleases calls buildReleases; reuse the checked snapshot instead of reading live main again.
  manifest.buildReleases = async () => [{ ...release, prerelease: true, makeLatest: false }];
  try {
    await manifest.createReleases();
  } catch (error) {
    if (!(error instanceof Errors.DuplicateReleaseError)) throw error;
    process.exitCode = 3;
  }
}

cut().catch((error) => {
  console.error(error instanceof Error ? error.message : error);
  process.exitCode = 1;
});
