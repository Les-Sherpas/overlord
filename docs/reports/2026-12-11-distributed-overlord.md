# Distributed Overlord: a central Overlord with remote nodes

Summary of the design in [docs/design/distributed-overlord/README.md](../design/distributed-overlord/README.md).
Status: proposed; no code until the owner approves the spec.

## What it is

One central Overlord on the server holds the board, tickets, merge slots and the database. A node is the same
overlordd started with an outbound link to the central, on the laptop or another machine. It runs its own omp and
its own sessions, and it never merges or decides. The central places each task: the user's explicit target first
("on my laptop"), then locality of the replica, then the server for long tasks, then capability and load.

## Topology

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 300" width="640" height="300" role="img" aria-label="Central server with two nodes connecting outward over the tailnet">
  <rect x="0" y="0" width="640" height="300" fill="#ffffff"/>
  <rect x="200" y="20" width="240" height="110" rx="8" fill="#eef3ff" stroke="#3050a0" stroke-width="2"/>
  <text x="320" y="48" text-anchor="middle" font-family="sans-serif" font-size="16" font-weight="bold" fill="#1a1a1a">Central (server)</text>
  <text x="320" y="72" text-anchor="middle" font-family="sans-serif" font-size="12" fill="#1a1a1a">board, tickets, merge slots, DB</text>
  <text x="320" y="92" text-anchor="middle" font-family="sans-serif" font-size="12" fill="#1a1a1a">placement, replicas, Mimic hub</text>
  <rect x="20" y="190" width="200" height="90" rx="8" fill="#f4f4f4" stroke="#555" stroke-width="1.5"/>
  <text x="120" y="218" text-anchor="middle" font-family="sans-serif" font-size="14" font-weight="bold" fill="#1a1a1a">Node: laptop</text>
  <text x="120" y="242" text-anchor="middle" font-family="sans-serif" font-size="12" fill="#1a1a1a">overlordd --node, own omp</text>
  <rect x="420" y="190" width="200" height="90" rx="8" fill="#f4f4f4" stroke="#555" stroke-width="1.5"/>
  <text x="520" y="218" text-anchor="middle" font-family="sans-serif" font-size="14" font-weight="bold" fill="#1a1a1a">Node: build box</text>
  <text x="520" y="242" text-anchor="middle" font-family="sans-serif" font-size="12" fill="#1a1a1a">overlordd --node, own omp</text>
  <line x1="120" y1="190" x2="260" y2="130" stroke="#3050a0" stroke-width="2" marker-end="url(#arrow)"/>
  <line x1="520" y1="190" x2="380" y2="130" stroke="#3050a0" stroke-width="2" marker-end="url(#arrow)"/>
  <text x="120" y="165" font-family="sans-serif" font-size="11" fill="#3050a0">outbound WSS, tailnet</text>
  <text x="520" y="165" text-anchor="end" font-family="sans-serif" font-size="11" fill="#3050a0">outbound WSS, tailnet</text>
  <defs>
    <marker id="arrow" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto">
      <path d="M0,0 L8,4 L0,8 z" fill="#3050a0"/>
    </marker>
  </defs>
  <text x="320" y="290" text-anchor="middle" font-family="sans-serif" font-size="11" fill="#555">Nodes open the connection; the central never dials in. Secrets stay on each node.</text>
</svg>

## Example 1: "install Homebrew on my laptop"

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 170" width="640" height="170" role="img" aria-label="Flow: chat to central, sub-agent on laptop, approval, user types sudo, result">
  <rect x="0" y="0" width="640" height="170" fill="#ffffff"/>
  <g font-family="sans-serif" font-size="12" fill="#1a1a1a">
    <rect x="10" y="60" width="110" height="50" rx="6" fill="#eef3ff" stroke="#3050a0"/>
    <text x="65" y="82" text-anchor="middle">Chat (central)</text>
    <text x="65" y="98" text-anchor="middle">explicit: laptop</text>
    <rect x="150" y="60" width="110" height="50" rx="6" fill="#f4f4f4" stroke="#555"/>
    <text x="205" y="82" text-anchor="middle">Sub-agent on</text>
    <text x="205" y="98" text-anchor="middle">laptop plans it</text>
    <rect x="290" y="60" width="110" height="50" rx="6" fill="#fff7e6" stroke="#a06000"/>
    <text x="345" y="82" text-anchor="middle">Approval card</text>
    <text x="345" y="98" text-anchor="middle">exact cmd + hash</text>
    <rect x="430" y="60" width="90" height="50" rx="6" fill="#f4f4f4" stroke="#555"/>
    <text x="475" y="82" text-anchor="middle">User types</text>
    <text x="475" y="98" text-anchor="middle">sudo on laptop</text>
    <rect x="530" y="60" width="100" height="50" rx="6" fill="#eef8ee" stroke="#2a7a2a"/>
    <text x="580" y="82" text-anchor="middle">Done, brew</text>
    <text x="580" y="98" text-anchor="middle">version on board</text>
  </g>
  <g stroke="#3050a0" stroke-width="1.5" fill="none">
    <line x1="120" y1="85" x2="150" y2="85"/>
    <line x1="260" y1="85" x2="290" y2="85"/>
    <line x1="400" y1="85" x2="430" y2="85"/>
    <line x1="520" y1="85" x2="530" y2="85"/>
  </g>
  <text x="320" y="150" text-anchor="middle" font-family="sans-serif" font-size="11" fill="#555">Nothing runs before the user approves the exact command. The password is typed only on the laptop.</text>
</svg>

## Example 2: "run this huge refactoring"

<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 170" width="640" height="170" role="img" aria-label="Flow: durable task placed on server worktree, runs, merges through central slots">
  <rect x="0" y="0" width="640" height="170" fill="#ffffff"/>
  <g font-family="sans-serif" font-size="12" fill="#1a1a1a">
    <rect x="10" y="60" width="130" height="50" rx="6" fill="#eef3ff" stroke="#3050a0"/>
    <text x="75" y="82" text-anchor="middle">Task: refactor</text>
    <text x="75" y="98" text-anchor="middle">flagged durable</text>
    <rect x="170" y="60" width="130" height="50" rx="6" fill="#f4f4f4" stroke="#555"/>
    <text x="235" y="82" text-anchor="middle">Placement:</text>
    <text x="235" y="98" text-anchor="middle">server, long task</text>
    <rect x="330" y="60" width="130" height="50" rx="6" fill="#f4f4f4" stroke="#555"/>
    <text x="395" y="82" text-anchor="middle">Worktree on</text>
    <text x="395" y="98" text-anchor="middle">server, omp there</text>
    <rect x="490" y="60" width="140" height="50" rx="6" fill="#eef8ee" stroke="#2a7a2a"/>
    <text x="560" y="82" text-anchor="middle">Merge via slot</text>
    <text x="560" y="98" text-anchor="middle">laptop may sleep</text>
  </g>
  <g stroke="#3050a0" stroke-width="1.5" fill="none">
    <line x1="140" y1="85" x2="170" y2="85"/>
    <line x1="300" y1="85" x2="330" y2="85"/>
    <line x1="460" y1="85" x2="490" y2="85"/>
  </g>
  <text x="320" y="150" text-anchor="middle" font-family="sans-serif" font-size="11" fill="#555">The server runs it; a node only joins if the user later moves the replica, at a quiet point.</text>
</svg>

## Decisions that matter most

- Nodes connect outward over the tailnet with a per-node Ed25519 identity, one-time enrollment, revocable alone.
- One typed protocol, `overlord-node/1`, with the existing session-host frames carried unchanged.
- Single writer per worktree (central lease with epoch). Git is the only merge truth; a diverged replica becomes a branch.
- Live processes do not move; sessions move only between turns.
- Node sessions merge only through the central's slots; OAuth refresh tokens never reach a node.
- Machine changes need an approval of the exact command; a password is typed on the node only.

## Risks

- A node that is down mid-task waits by default; the user decides to move it.
- The central is a single point for merges and the board. A node keeps running but cannot merge while the central is down.

## Asked of the owner (defaults already in effect; see decisions.md)

1. Which machines are the first nodes? Default: the laptop.
2. Long-task threshold for the server? Default: 2 hours or `durable`.
3. Replicas exclude `.env*`, keys and `no-replica` repositories? Default: yes.
4. Replica size limit? Default: 2 GiB.
5. A durable task placed on the laptop by the user, when the laptop sleeps: keep it waiting, or offer a move? Default: it waits, and the board says so.
6. Mimic per-node keys? Default: one shared key until Mimic can issue per-node keys.

Pin title: "Distributed Overlord: central server, remote nodes, design for approval".
