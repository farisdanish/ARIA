# Biometric `.npz` Audit & Git History Purge Runbook

> **Status**: Audit Complete — History Purge **Pending Explicit Confirmation**  
> **Audit Date**: 2026-12-02

---

## 1. Read-Only Audit Findings

Both tracked `.npz` files under `RaspPiScript/` were inspected with `numpy.load(..., allow_pickle=False)` without printing raw vectors or identity strings:

| File | Size | Arrays & Shapes | Classification |
| :--- | :--- | :--- | :--- |
| `RaspPiScript/registered-faces-db.npz` | `22,224,726` bytes (~22 MB) | `arr_0`: `(322, 160, 160, 3)` `uint8`<br>`arr_1`: `(322,)` `<U16` (`42` unique labels)<br>`arr_2`: `(44, 160, 160, 3)` `uint8`<br>`arr_3`: `(44,)` `<U16` (`42` unique labels) | **Identifiable biometric data**: 366 aligned 160×160 RGB face images across 42 identities. |
| `RaspPiScript/registered-faces-db-embeddings.npz` | `696,364` bytes (~680 KB) | `arr_0`: `(322, 512)` `float32`<br>`arr_1`: `(322,)` `<U16` (`42` unique labels)<br>`arr_2`: `(44, 512)` `float32`<br>`arr_3`: `(44,)` `<U16` (`42` unique labels) | **Identifiable biometric embeddings**: 366 FaceNet 512-d vectors across 42 identities. |

**Conclusion**: Full Git history purge is required (merely running `git rm --cached` would leave all 366 face images and 512-d embeddings accessible in Git history).

---

## 2. Pre-Purge Protected Storage Backup

Copy both files to gitignored protected storage before rewriting history:

```bash
# Local workstation (gitignored by aria-app/instance/*)
cp RaspPiScript/registered-faces-db.npz aria-app/instance/registered-faces-db.npz
cp RaspPiScript/registered-faces-db-embeddings.npz aria-app/instance/registered-faces-db-embeddings.npz

# Production VM (ogumucodes-vm)
# Target directory: /home/aria/ARIA/aria-app/instance/
```

Ensure `RaspPiScript/*.npz` remains present in `.gitignore` (added in Phase 0).

---

## 3. History Purge Procedure (Requires Explicit Authorization)

1. **Freeze merges and coordinate**: Notify all contributors and pause deployments (`deploy.yml`) until re-cloning is complete.
2. **Create a fresh mirror clone** (never run `git filter-repo` directly on a working tree with uncommitted changes):
   ```bash
   git clone --mirror git@github.com:<owner>/ARIA.git ARIA-purge-mirror.git
   cd ARIA-purge-mirror.git
   git filter-repo --invert-paths \
     --path RaspPiScript/registered-faces-db.npz \
     --path RaspPiScript/registered-faces-db-embeddings.npz
   ```
3. **Force-push rewritten refs & tags**:
   ```bash
   git push --force --all
   git push --force --tags
   ```
4. **Exposure & remote ref review**:
   - Check GitHub Pull Request refs (`refs/pull/*/head`), release artifacts, forks, and GitHub Actions caches for retained copies.
   - Request GitHub Support garbage collection / cache purge if the repository is public and PR refs cached the blobs.
   - Rotate or invalidate any biometric training datasets if privacy policy requires re-enrollment.
5. **Re-clone on all machines** (do **not** `git pull` into old clones):
   - Local workstation: fresh clone or `git fetch --all && git reset --hard origin/master` after backing up `.agents/` and `aria-app/instance/`.
   - `ogumucodes-vm` (OCI production VM — preserves `aria-app/venv/`, `aria-app/instance/`, and `/etc/aria/.env` with zero service interruption):
     ```bash
     ssh ubuntu@149.118.139.48

     # 1. Ensure instance/ has the .npz files before resetting Git
     ls -lh /home/aria/ARIA/aria-app/instance/registered-faces-db*.npz
     sudo -u aria cp -n /home/aria/ARIA/RaspPiScript/registered-faces-db.npz /home/aria/ARIA/aria-app/instance/
     sudo -u aria cp -n /home/aria/ARIA/RaspPiScript/registered-faces-db-embeddings.npz /home/aria/ARIA/aria-app/instance/

     # 2. Re-align /home/aria/ARIA with rewritten origin/master & purge local Git objects
     sudo -u aria bash -c '
       cd /home/aria/ARIA
       git fetch origin
       git reset --hard origin/master
       git reflog expire --expire=now --all
       git gc --prune=now --aggressive
       git log --all --full-history -- RaspPiScript/registered-faces-db.npz RaspPiScript/registered-faces-db-embeddings.npz | wc -l
     '

     # 3. Verify services remain healthy before merging PRs to master
     sudo systemctl status aria valkey-server caddy --no-pager
     aria-health
     ```
   - Raspberry Pi edge devices: re-clone or sync embeddings solely via the authenticated `/api/faces` and `/api/facesembeds` Device API endpoints.
