# Quick Start - Multi-Agent System

## 5-Minute Setup

### Step 1: Enable the Agents

```bash
cat >> ~/.codex/config.toml << 'EOFCONFIG'

[planner_agent]
enabled = true
require_approval = true
max_iterations = 3

[critic_agent]
enabled = true
intervention_priority = "p1"
EOFCONFIG
```

### Step 2: Run Codex

```bash
cd codex-rs
cargo run --bin codex
```

### Step 3: Try It!

```
> "Add user authentication with JWT tokens"
```

**You'll see:**
1. 📋 Plan appears with 5-7 steps
2. Press **A** to approve
3. Steps execute one by one
4. ⚠️ Critic reviews each step
5. If issues found → intervention UI appears
6. Press **C/A/F** to continue/abort/fix

That's it! You're using the multi-agent system.

---

## Common Configurations

### Balanced (Recommended)

```toml
[planner_agent]
enabled = true
require_approval = true

[critic_agent]
enabled = true
intervention_priority = "p1"  # Pause for serious issues
```

### Safe (For Learning)

```toml
[planner_agent]
enabled = true
require_approval = true

[critic_agent]
enabled = true
auto_pause_on_findings = true  # Pause for EVERYTHING
```

### Fast (For Prototyping)

```toml
[planner_agent]
enabled = false  # Skip planning

[critic_agent]
enabled = true
# No intervention_priority = advisory only
```

---

## Keyboard Cheat Sheet

### When Plan Appears
- **A** - Approve and start execution
- **R** - Request changes to plan
- **X** - Reject plan

### When Critic Pauses
- **C** - Continue anyway (accept risk)
- **A** - Abort (stop execution)
- **F** - Fix manually (abort for manual fix)

---

## Example Session

```
$ cargo run --bin codex

> "Add rate limiting to API"

📋 Plan (Iteration 1) - Awaiting Approval
───────────────────────────────────────
1. [RESEARCH] Review current middleware
2. [DESIGN] Choose rate limit strategy
3. [IMPLEMENT] Add rate limiter middleware
4. [TEST] Add tests
5. [DOCUMENT] Update API docs

[A]pprove  [R]equest Changes  [X] Reject

> A

✓ Step 1 complete
✓ Step 2 complete

[Step 3] Creating rate limiter...
⚠️  Critic Review - P1 HIGH - APPROVAL REQUIRED
───────────────────────────────────────
Rate limit counter is not thread-safe.
Using HashMap without mutex will cause race conditions.

Recommend: Use Arc<Mutex<HashMap>> or atomic counter.

[C]ontinue Anyway  [A]bort  [F]ix & Retry

> F

→ Execution aborted. You can now fix manually.
```

---

## Tips

### Getting Better Plans

1. **Be specific in your task description:**
   - ❌ "Add auth"
   - ✅ "Add JWT-based authentication with password hashing and refresh tokens"

2. **Provide context if available:**
   - Mention relevant files
   - Describe existing patterns
   - Note constraints

3. **Use refinement:**
   - First plan not perfect? Press 'R'
   - Give specific feedback
   - Planner will revise

### Getting Better Reviews

1. **Set appropriate threshold:**
   - Learning? Use `p2` or `auto_pause_on_findings`
   - Experienced? Use `p1`
   - Production? Use `p0`

2. **Customize the prompt:**
   - Focus on what matters to you
   - Add domain-specific checks
   - Adjust tone

3. **Learn from findings:**
   - Critic catches real issues
   - Use findings to improve your prompts
   - Adjust threshold as you build trust

---

## Troubleshooting

### Nothing happens
- Check `enabled = true` in config
- Verify OpenAI API key is set
- Check logs: `RUST_LOG=debug cargo run --bin codex`

### Critic never pauses
- Must set `intervention_priority` to pause
- OR set `auto_pause_on_findings = true`
- Without these, critic runs in advisory mode only

### Plan doesn't execute
- Did you press 'A' to approve?
- Check if task is stuck (Ctrl+C to interrupt)
- Try with simpler task first

---

## Next Steps

1. **Try it:** Run Codex with config above
2. **Experiment:** Try different threshold settings
3. **Customize:** Create your own prompts
4. **Share:** Tell us what you build!

**Documentation:** See `IMPLEMENTATION_STATUS.md` for complete details

**Happy coding with your AI team!** 🤖🤖🤖
