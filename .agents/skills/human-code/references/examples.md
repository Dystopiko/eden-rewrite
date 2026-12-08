# Before and After Examples

Each pair shows the same behavior. The "before" is the over-commented, over-abstracted style to
avoid, and the "after" is the target. The languages vary on purpose: the rules stay the same, and
only the idioms change.

## 1. Fetching Exchange Rates with a Fallback (Python)

Before:

```python
# ===================== Rate Fetching =====================

def get_rates(self):
    """Gets the rates."""
    # Try to fetch the rates
    try:
        # Make the request
        response = requests.get(self.url)
        # Check if the response is OK
        if response.status_code == 200:
            # Parse the JSON
            data = response.json()
            # Return the rates
            return data["rates"]
        else:
            print("Error: " + str(response.status_code))
            return None
    except Exception as e:
        # Handle any errors robustly
        print("An unexpected error occurred: " + str(e))
        return None
```

After:

```python
def fetch_rates(self) -> dict[str, Decimal]:
    try:
        response = requests.get(RATES_URL, timeout=REQUEST_TIMEOUT_SECS)
        response.raise_for_status()
    except requests.RequestException as error:
        # Yesterday's rates are close enough for display, and much better
        # than failing the whole checkout page.
        log.warning(f"rates: request failed, using cached rates ({error})")
        return self._cached_rates

    rates = {code: Decimal(str(value)) for code, value in response.json()["rates"].items()}
    self._cached_rates = rates

    log.info(f"rates: fetched {len(rates)} currencies")
    return rates
```

What changed: the catch-all became the one error family that can actually happen, the fallback
returns early, and the only comment left explains why a stale value is acceptable.

## 2. Serving from Cache (TypeScript)

Before:

```ts
// Check if we have it in the cache
const cached = cache.get(key);
if (cached) {
  // Refresh it
  refresh(key);
  // Return the cached value
  return cached;
} else {
  // Fetch the value
  const value = await fetchProfile(key);
  // Store it in the cache
  cache.set(key, value);
  // Return the value
  return value;
}
```

After:

```ts
const cached = cache.get(userId);
if (cached) {
  // Refresh in the background without awaiting it. A profile that is a few
  // seconds old is fine, and the page shouldn't wait on the network for it.
  void refreshProfile(userId);
  return cached;
}

// Nothing cached means this is the user's first request, so we have to wait.
const profile = await fetchProfile(userId);
cache.set(userId, profile);
return profile;
```

The code was already clear. The comments now explain the two decisions a reviewer would question.

## 3. Doc Comments on a Small Public API (Rust)

Before:

```rust
/// The timeout.
pub timeout: u64,

/// Gets the config path.
///
/// # Returns
///
/// The config path.
pub fn config_path() -> Option<PathBuf> { ... }
```

After:

```rust
/// How long to wait for the server's first response byte, in milliseconds.
pub timeout_ms: u64,

/// Returns the config file to load, taken from the first location that exists:
///
/// 1. The path in the `APP_CONFIG` environment variable
/// 2. `./app.toml` in the working directory
/// 3. `app/app.toml` in the user's config directory
///
/// Returns `None` when none of them exist, and the caller should fall back to defaults.
pub fn config_path() -> Option<PathBuf> { ... }
```

## 4. A Database Transaction (Go)

```go
// TransferFunds moves amount cents from one account to another in a single
// transaction. It fails without changing either balance if the source account
// doesn't have enough funds.
func (s *Store) TransferFunds(ctx context.Context, from, to AccountID, amount int64) error {
	if amount <= 0 {
		return fmt.Errorf("transfer amount must be positive, got %d", amount)
	}

	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return fmt.Errorf("begin transfer: %w", err)
	}

	// Rollback is a no-op after a successful Commit, so deferring it is safe.
	defer tx.Rollback()

	// Lock both rows in ID order so two opposite transfers can't deadlock.
	first, second := from, to
	if second < first {
		first, second = second, first
	}
	if err := lockAccounts(ctx, tx, first, second); err != nil {
		return err
	}

	if err := debit(ctx, tx, from, amount); err != nil {
		return err
	}
	if err := credit(ctx, tx, to, amount); err != nil {
		return err
	}

	return tx.Commit()
}
```

## 5. An Order State Machine (C#)

```csharp
public enum OrderStatus
{
    Pending,
    Paid,
    Shipped,
    Cancelled,
}

public void TransitionTo(OrderStatus target)
{
    switch (target)
    {
        case OrderStatus.Paid when Status == OrderStatus.Pending:
        case OrderStatus.Shipped when Status == OrderStatus.Paid:
        case OrderStatus.Cancelled when Status != OrderStatus.Shipped:
            logger.LogInformation("Order: {Id} moved from {From} to {To}", Id, Status, target);
            break;
        default:
            logger.LogError("Order: {Id} cannot move from {From} to {To}", Id, Status, target);
            return;
    }

    Status = target;
    RefreshAvailableActions();
}

private void RefreshAvailableActions()
{
    CanCancel = Status is OrderStatus.Pending or OrderStatus.Paid;
    CanShip = Status == OrderStatus.Paid;
}
```

## 6. Workers Report, Owners Decide (JavaScript)

```js
export class UploadQueue {
  start(file) {
    const worker = new UploadWorker(file);

    // The worker only reports what happened. Retry policy lives here so every
    // worker follows the same rules.
    worker.on("finished", () => this.onUploadFinished(file));
    worker.on("failed", (error) => this.onUploadFailed(file, error));
    worker.on("cancelRequested", () => this.onCancelRequested(worker));

    worker.run();
  }

  onUploadFailed(file, error) {
    if (file.attempts >= MAX_UPLOAD_ATTEMPTS) {
      console.error(`UploadQueue: giving up on ${file.path} (${error.message})`);
      return;
    }

    // TODO: Resume from the last confirmed chunk instead of restarting from zero.
    file.attempts += 1;
    this.start(file);
  }
}
```

## 7. Mappings, Links, and TODOs (Any Language)

```python
def slugify(title: str) -> str:
    """Returns a URL-safe slug for a title.

    Accents are stripped rather than encoded, so slugs stay readable.
    """
    # "Hello, World!" -> "hello-world"
    # "  Déjà vu  "   -> "deja-vu"
    ascii_title = unicodedata.normalize("NFKD", title).encode("ascii", "ignore").decode()
    return re.sub(r"[^a-z0-9]+", "-", ascii_title.lower()).strip("-")
```

```ts
/** Delay before the first retry, in milliseconds. */
const BASE_RETRY_DELAY_MS = 250;

export function nextRetryDelay(attempt: number): number {
  if (attempt <= 0) return 0;

  // Cap the backoff so a long outage doesn't push retries out by hours.
  // https://aws.amazon.com/builders-library/timeouts-retries-and-backoff-with-jitter/
  return Math.min(BASE_RETRY_DELAY_MS * 2 ** attempt, MAX_RETRY_DELAY_MS);
}
```

```rust
pub fn page(&self, number: usize, size: usize) -> &[Invoice] {
    if size == 0 {
        return &[];
    }

    // TODO: Switch to cursor-based pagination once invoices can be deleted,
    // because offsets will skip rows when earlier pages shrink.
    let start = (number * size).min(self.invoices.len());
    let end = (start + size).min(self.invoices.len());
    &self.invoices[start..end]
}
```
