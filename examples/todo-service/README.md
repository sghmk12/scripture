# Example: todo-service

A tiny Python service with a [Scripture](../../README.md) sidecar in [`scripture/`](scripture/README.md).
It shows entity granularity, kinds (`system`, `module`, `data`, `interface`, `class`,
`utility`), relations (`implements`, `uses`) and a lock recorded at baseline.

```bash
cd examples/todo-service
scripture check && scripture status      # valid, nothing pending
git apply changes/01-add-due-date.patch  # a spec change
scripture diff                           # what changed, semantically
scripture apply                          # let an agent implement it
python -m unittest -q                    # verification
```

`changes/` holds pre-written spec diffs used by the manual real-agent run (`scripts/e2e-agent.sh`).
