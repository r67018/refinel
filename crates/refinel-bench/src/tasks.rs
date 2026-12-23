use crate::modes::{BenchMode, encode_app_for_mode, full_language_guide};
use refinel_core::ast::parse_app;
use refinel_core::{MockCapabilityHost, ResolvedPropValue, Runtime, RuntimeValue};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BenchTask {
    pub id: &'static str,
    pub title_ja: &'static str,
    pub category_ja: &'static str,
    pub starter_rfl: Option<&'static str>,
    pub golden_rfl: &'static str,
    pub specification: &'static str,
}

pub const ALL_TASKS: &[BenchTask] = &[
    TASK_1_INVOICE,
    TASK_2_INVENTORY,
    TASK_3_APPROVAL,
    TASK_4_SLA,
    TASK_5_CRM_EXT,
    TASK_6_SUBSCRIPTION,
];

pub fn find_task(id: &str) -> Option<&'static BenchTask> {
    ALL_TASKS.iter().find(|t| t.id == id)
}

pub fn build_task_prompt(task: &BenchTask, mode: BenchMode) -> Result<String, String> {
    let guide = full_language_guide(mode);
    let output_rule = match mode {
        BenchMode::JsonOnly => {
            "Output ONLY the raw JSON object for the complete application. Do NOT include any explanation outside the JSON."
        }
        BenchMode::Hybrid => {
            "Output ONLY the raw Hybrid JSON object for the complete application (JSON structure/UI with DSL strings for logic). Do NOT include any explanation outside the JSON."
        }
        BenchMode::DslOnly => {
            "Output ONLY the raw `.rfl` S-expression `(app ...)` for the complete application. Do NOT include any explanation outside the S-expression."
        }
        BenchMode::TsDsl => {
            "Output ONLY the raw TS-DSL `app ... { ... }` definition for the complete application. Do NOT include any explanation outside the code."
        }
    };

    let starter_section = if let Some(starter_src) = task.starter_rfl {
        let app = parse_app(starter_src).map_err(|e| format!("starter parse error: {e}"))?;
        let encoded = encode_app_for_mode(&app, mode)?;
        format!(
            "\n## Existing Application to Extend (keep all existing records, enums, states, functions, actions, and UI node IDs intact while adding the requested features)\n```\n{encoded}\n```\n"
        )
    } else {
        String::new()
    };

    Ok(format!(
        "You are implementing a Refinel business application.\n\
         {output_rule}\n\n\
         {guide}\n\n\
         # Task Specification: {title}\n\
         {spec}\n\
         {starter_section}\n\
         Remember: {output_rule}",
        title = task.title_ja,
        spec = task.specification,
    ))
}

fn node_string_prop(rt: &Runtime, node_id: &str, prop_name: &str) -> Result<String, String> {
    let node = rt
        .find_rendered_node(node_id)
        .ok_or_else(|| format!("rendered UI node '{node_id}' not found"))?;
    let prop = node
        .props
        .iter()
        .find(|p| p.name == prop_name)
        .ok_or_else(|| format!("node '{node_id}' is missing property '{prop_name}'"))?;
    match &prop.value {
        ResolvedPropValue::String { value } => Ok(value.clone()),
        other => Err(format!(
            "node '{node_id}' property '{prop_name}' expected string, got {other:?}"
        )),
    }
}

fn node_state_active(rt: &Runtime, node_id: &str, state_name: &str) -> Result<bool, String> {
    let node = rt
        .find_rendered_node(node_id)
        .ok_or_else(|| format!("rendered UI node '{node_id}' not found"))?;
    let st = node
        .states
        .iter()
        .find(|s| s.name == state_name)
        .ok_or_else(|| {
            format!("node '{node_id}' is missing component state override '{state_name}'")
        })?;
    Ok(st.active)
}

fn assert_eq_val<T: PartialEq + std::fmt::Debug>(
    actual: T,
    expected: T,
    context: &str,
) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("{context}: expected {expected:?}, got {actual:?}"))
    }
}

pub async fn run_task_assertions(task: &BenchTask, rt: &mut Runtime) -> Result<usize, String> {
    match task.id {
        "invoice_billing" => check_task_1_invoice(rt).await,
        "inventory_validation" => check_task_2_inventory(rt).await,
        "approval_workflow" => check_task_3_approval(rt).await,
        "sla_analytics" => check_task_4_sla(rt).await,
        "crm_feature_extension" => check_task_5_crm(rt).await,
        "subscription_proration" => check_task_6_subscription(rt).await,
        other => Err(format!("unknown task id '{other}'")),
    }
}

// ===========================================================================
// TASK 1: Invoice Billing, Tiered Discount & Tax Calculator
// ===========================================================================

const TASK_1_INVOICE: BenchTask = BenchTask {
    id: "invoice_billing",
    title_ja: "請求書・段階割引・税計算アプリ",
    category_ja: "算術計算・リスト集計・動的UI",
    starter_rfl: None,
    specification: r###"Build app `InvoiceApp` with screen `Home` implementing a client-side invoice calculator.

### Data Model & Screen State
1. Record `LineItem` with fields:
   - `id` (`int`), `name` (`string`), `unit-price` (`int`), `qty` (`int`), `taxable` (`bool`)
2. Screen `Home` states:
   - `items` (`list<LineItem>`): initial list with 2 items:
     - `(id=1, name="Cloud Seat", unit-price=3000, qty=2, taxable=true)`
     - `(id=2, name="Support Pack", unit-price=1500, qty=1, taxable=false)`
   - `coupon` (`string`): initial `""`
   - `draft-name` (`string`): initial `""`
   - `draft-price` (`int`): initial `2000`

### Pure Functions (defined at app or `Home` screen level)
1. `calc-subtotal(items: list<LineItem>) -> int`:
   Sum of `unit-price * qty` across all items.
2. `calc-volume-discount(subtotal: int) -> int`:
   - If `subtotal >= 10000`, integer division `(subtotal * 10) / 100`
   - Else if `subtotal >= 5000`, integer division `(subtotal * 5) / 100`
   - Else `0`
3. `calc-coupon-discount(after-volume: int, coupon: string) -> int`:
   - Normalize `coupon` with `upper(trim(coupon))`.
   - If normalized coupon equals `"VIP500"`, return `min(after-volume, 500)`;
   - Else if normalized coupon equals `"SAVE1000"` and `after-volume >= 8000`, return `1000`;
   - Else `0`.
4. `calc-tax(items: list<LineItem>) -> int`:
   Sum of `unit-price * qty` ONLY for items where `taxable` is `true`, multiplied by `10` and integer-divided by `100` (`(taxable_sum * 10) / 100`).
5. `calc-grand-total(items: list<LineItem>, coupon: string) -> int`:
   Let `sub = calc-subtotal(items)`, `vol = calc-volume-discount(sub)`, `after_vol = sub - vol`, `cpn = calc-coupon-discount(after_vol, coupon)`, `tax = calc-tax(items)`. Return `(after_vol - cpn) + tax`.

### Actions on `Home`
1. `adjust-qty(target-id: int, delta: int)`:
   Update `items`: for the item with `id = target-id`, set `qty` to `qty + delta`, and remove any item whose resulting `qty <= 0`.
2. `add-item()`:
   If `not(empty?(trim(draft-name)))` and `draft-price > 0`, append a new `LineItem` with:
   - `id`: `(fold items 0 (fn [mx it] (max mx (. it id)))) + 1`
   - `name`: `trim(draft-name)`
   - `unit-price`: `draft-price`
   - `qty`: `1`
   - `taxable`: `true`
   and reset `draft-name` to `""`.
3. `clear-coupon()`: set `coupon` to `""`.

### Required UI Nodes on `Home`
- Color/space/radius tokens as needed (must all be declared in `tokens`).
- `text` with `id: "subtotal_text"` whose `value` equals `(str "Subtotal: " (calc-subtotal items))`
- `text` with `id: "total_text"` whose `value` equals `(str "Total: " (calc-grand-total items coupon))`
- `text-field` with `id: "coupon_input"` bound to `coupon`
- `text-field` with `id: "name_input"` bound to `draft-name`
- `button` with `id: "add_item_btn"` calling `add-item`
- `button` with `id: "clear_coupon_btn"` calling `clear-coupon`
- `for` loop with `id: "items_list"` iterating over `items` (key `item.id`) rendering each row with inc/dec buttons calling `adjust-qty`."###,
    golden_rfl: r###"(app InvoiceApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F8FAFC" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :muted :light "#64748B" :dark "#94A3B8")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (space :sm 8)
    (space :md 16)
    (space :lg 24)
    (radius :md 12))

  (record LineItem
    (id :int)
    (name :string)
    (unit-price :int)
    (qty :int)
    (taxable :bool))

  (fn calc-subtotal [items (list LineItem)] :int
    (fold items 0 (fn [acc it] (+ acc (* (. it unit-price) (. it qty))))))

  (fn calc-volume-discount [subtotal :int] :int
    (if (>= subtotal 10000)
      (/ (* subtotal 10) 100)
      (if (>= subtotal 5000)
        (/ (* subtotal 5) 100)
        0)))

  (fn calc-coupon-discount [after-volume :int coupon :string] :int
    (let [code (upper (trim coupon))]
      (if (= code "VIP500")
        (min after-volume 500)
        (if (and (= code "SAVE1000") (>= after-volume 8000))
          1000
          0))))

  (fn calc-tax [items (list LineItem)] :int
    (let [taxable-sum (fold items 0 (fn [acc it] (if (. it taxable) (+ acc (* (. it unit-price) (. it qty))) acc)))]
      (/ (* taxable-sum 10) 100)))

  (fn calc-grand-total [items (list LineItem) coupon :string] :int
    (let [sub (calc-subtotal items)
          vol (calc-volume-discount sub)
          after-vol (- sub vol)
          cpn (calc-coupon-discount after-vol coupon)
          tax (calc-tax items)]
      (+ (- after-vol cpn) tax)))

  (screen Home
    (state items (list LineItem)
      [(LineItem :id 1 :name "Cloud Seat" :unit-price 3000 :qty 2 :taxable true)
       (LineItem :id 2 :name "Support Pack" :unit-price 1500 :qty 1 :taxable false)])
    (state coupon :string "")
    (state draft-name :string "")
    (state draft-price :int 2000)

    (action adjust-qty [target-id :int delta :int]
      (let [updated (map items (fn [it] (if (= (. it id) target-id) (with it :qty (+ (. it qty) delta)) it)))]
        (set! items (filter updated (fn [it] (> (. it qty) 0))))))

    (action add-item []
      (let [cleaned (trim draft-name)]
        (if (and (not (empty? cleaned)) (> draft-price 0))
          (let [next-id (+ (fold items 0 (fn [mx it] (max mx (. it id)))) 1)]
            (do
              (set! items (append items (LineItem :id next-id :name cleaned :unit-price draft-price :qty 1 :taxable true)))
              (set! draft-name ""))))))

    (action clear-coupon []
      (set! coupon ""))

    (view
      (vstack :id "root" :gap :space/md :padding :space/lg :bg :color/bg :width 440
        (text :id "subtotal_text" :value (str "Subtotal: " (calc-subtotal items)) :size 16 :color :color/text)
        (text :id "total_text" :value (str "Total: " (calc-grand-total items coupon)) :size 20 :weight :bold :color :color/primary)
        (hstack :id "coupon_row" :gap :space/sm
          (text-field :id "coupon_input" :placeholder "Coupon" :bind coupon :width 260)
          (button :id "clear_coupon_btn" :label "Clear" :bg :color/surface :color :color/text :radius :radius/md :on-tap (call clear-coupon)))
        (hstack :id "add_row" :gap :space/sm
          (text-field :id "name_input" :placeholder "New item" :bind draft-name :width 260)
          (button :id "add_item_btn" :label "Add" :bg :color/primary :color :color/on-accent :radius :radius/md :on-tap (call add-item)))
        (vstack :id "items_box" :gap :space/sm
          (for :id "items_list" [item items] :key (. item id)
            (hstack :id "item_row" :gap :space/sm :padding :space/sm :bg :color/surface :radius :radius/md
              (text :id "item_label" :value (str (. item name) " x" (. item qty)) :size 14 :color :color/text :width 220)
              (button :id "dec_btn" :label "-" :bg :color/bg :color :color/text :on-tap (call adjust-qty (. item id) -1))
              (button :id "inc_btn" :label "+" :bg :color/primary :color :color/on-accent :on-tap (call adjust-qty (. item id) 1)))))))))
"###,
};

async fn check_task_1_invoice(rt: &mut Runtime) -> Result<usize, String> {
    let host = MockCapabilityHost::new();
    let mut checks = 0usize;

    // Initial: item1 = 3000*2 (taxable=6000 -> tax=600), item2 = 1500*1 (non-taxable).
    // subtotal = 7500, vol = 375 (5%), after_vol = 7125, tax = 600 -> total = 7725.
    assert_eq_val(
        node_string_prop(rt, "subtotal_text", "value")?,
        "Subtotal: 7500".to_string(),
        "initial subtotal_text",
    )?;
    checks += 1;
    assert_eq_val(
        node_string_prop(rt, "total_text", "value")?,
        "Total: 7725".to_string(),
        "initial total_text",
    )?;
    checks += 1;

    // Coupon normalization: "  vip500 " -> -500 => 7225
    rt.set_state("coupon", RuntimeValue::Str("  vip500 ".to_string()))
        .map_err(|e| format!("set_state coupon: {e}"))?;
    assert_eq_val(
        node_string_prop(rt, "total_text", "value")?,
        "Total: 7225".to_string(),
        "vip500 total_text",
    )?;
    checks += 1;

    // Increment item 1 qty to 3 -> item1 = 9000 (tax=900), item2 = 1500 -> sub = 10500.
    // vol = 1050 (10%), after_vol = 9450. With SAVE1000 (>=8000) -> 8450 + 900 = 9350.
    rt.set_state("coupon", RuntimeValue::Str("save1000".to_string()))
        .map_err(|e| format!("set_state save1000: {e}"))?;
    rt.dispatch_action(
        "adjust-qty",
        &[RuntimeValue::Int(1), RuntimeValue::Int(1)],
        &host,
    )
    .await
    .map_err(|e| format!("adjust-qty +1: {e}"))?;
    assert_eq_val(
        node_string_prop(rt, "subtotal_text", "value")?,
        "Subtotal: 10500".to_string(),
        "10k tier subtotal_text",
    )?;
    assert_eq_val(
        node_string_prop(rt, "total_text", "value")?,
        "Total: 9350".to_string(),
        "10k tier + SAVE1000 total_text",
    )?;
    checks += 2;

    // Add item via draft-name ("  Addon  ") -> price=2000, qty=1, taxable=true
    rt.set_state("draft-name", RuntimeValue::Str("  Addon  ".to_string()))
        .map_err(|e| format!("set_state draft-name: {e}"))?;
    rt.dispatch_action("add-item", &[], &host)
        .await
        .map_err(|e| format!("add-item: {e}"))?;
    assert_eq_val(
        rt.state().get("draft-name"),
        Some(&RuntimeValue::Str(String::new())),
        "draft-name reset after add-item",
    )?;
    assert_eq_val(
        node_string_prop(rt, "subtotal_text", "value")?,
        "Subtotal: 12500".to_string(),
        "subtotal after add-item",
    )?;
    checks += 2;

    // Remove item 2 by decrementing qty by -1 (1 -> 0 => filtered out)
    rt.dispatch_action(
        "adjust-qty",
        &[RuntimeValue::Int(2), RuntimeValue::Int(-1)],
        &host,
    )
    .await
    .map_err(|e| format!("adjust-qty remove: {e}"))?;
    rt.dispatch_action("clear-coupon", &[], &host)
        .await
        .map_err(|e| format!("clear-coupon: {e}"))?;
    // Remaining: item1 (9000, taxable) + item3 (2000, taxable) = 11000. vol=1100 -> 9900 + tax 1100 = 11000.
    assert_eq_val(
        node_string_prop(rt, "total_text", "value")?,
        "Total: 11000".to_string(),
        "total after item removal and clear-coupon",
    )?;
    checks += 1;

    Ok(checks)
}

// ===========================================================================
// TASK 2: Inventory Stock Validation with Payload Enum, Option & Result Match
// ===========================================================================

const TASK_2_INVENTORY: BenchTask = BenchTask {
    id: "inventory_validation",
    title_ja: "在庫入出庫・多段バリデーションアプリ",
    category_ja: "Result・Option・ペイロード付きEnum・パターンマッチ",
    starter_rfl: None,
    specification: r###"Build app `InventoryApp` with screen `Home` implementing warehouse stock receive/ship operations with typed `result` and `option` validation.

### Data Model & Screen State
1. Record `StockItem`: `sku` (`string`), `qty` (`int`)
2. Enum `StockError` with variants:
   - `EmptySku` (no payload)
   - `InvalidQty` (no payload)
   - `NotFound` (no payload)
   - `InsufficientStock` (payload `int`: current available quantity)
3. Screen `Home` states:
   - `stock` (`list<StockItem>`): initial `[ (sku="BOLT-10", qty=25), (sku="NUT-20", qty=8) ]`
   - `sku-input` (`string`): initial `""`
   - `qty-input` (`string`): initial `""`
   - `error-msg` (`string`): initial `""`

### Pure Functions
1. `parse-request(raw-sku: string, raw-qty: string) -> result<StockItem, StockError>`:
   - `cleaned-sku = upper(trim(raw-sku))`
   - If `empty?(cleaned-sku)`, return `err(StockError/EmptySku)`.
   - Parse `trim(raw-qty)` with `parse-int` (which returns `result<int, string>`):
     - If `err(_)`, return `err(StockError/InvalidQty)`.
     - If `ok(n)` and `n <= 0`, return `err(StockError/InvalidQty)`.
     - If `ok(n)` and `n > 0`, return `ok(StockItem(sku=cleaned-sku, qty=n))`.
2. `apply-receive(stock: list<StockItem>, req: StockItem) -> list<StockItem>`:
   - If an item with `item.sku = req.sku` exists in `stock`, update that item's `qty` to `item.qty + req.qty`.
   - Otherwise append `req` to the end of `stock`.
3. `apply-ship(stock: list<StockItem>, req: StockItem) -> result<list<StockItem>, StockError>`:
   - Look up `req.sku` in `stock` using `find`:
     - If `none`, return `err(StockError/NotFound)`.
     - If `some(found)`:
       - If `found.qty < req.qty`, return `err(StockError/InsufficientStock(found.qty))`.
       - Else return `ok(...)` where the matching item's `qty` is `found.qty - req.qty` (keep the item in `stock` even when `qty` becomes `0`).
4. `format-stock-error(e: StockError) -> string`:
   - `EmptySku` -> `"SKU required"`
   - `InvalidQty` -> `"Positive integer required"`
   - `NotFound` -> `"SKU not found"`
   - `InsufficientStock(avail)` -> `(str "Insufficient stock: " avail)`
5. `total-units(stock: list<StockItem>) -> int`:
   Sum of `qty` across all items in `stock`.

### Actions on `Home`
1. `receive-stock()`:
   Match `parse-request(sku-input, qty-input)`:
   - `ok(req)`: update `stock` with `apply-receive(stock, req)`, clear `sku-input` to `""`, `qty-input` to `""`, and `error-msg` to `""`.
   - `err(e)`: set `error-msg` to `format-stock-error(e)`.
2. `ship-stock()`:
   Match `parse-request(sku-input, qty-input)`:
   - `err(e)`: set `error-msg` to `format-stock-error(e)`.
   - `ok(req)`: match `apply-ship(stock, req)`:
     - `ok(next-stock)`: set `stock` to `next-stock`, clear `sku-input` to `""`, `qty-input` to `""`, and `error-msg` to `""`.
     - `err(e)`: set `error-msg` to `format-stock-error(e)`.

### Required UI Nodes on `Home`
- `text` with `id: "units_summary"` whose `value` equals `(str "Units: " (total-units stock))`
- `text-field` with `id: "sku_field"` bound to `sku-input`
- `text-field` with `id: "qty_field"` bound to `qty-input`
- `button` with `id: "receive_btn"` calling `receive-stock`
- `button` with `id: "ship_btn"` calling `ship-stock`
- `if` node with `id: "error_switch"` on `not(empty?(error-msg))`:
  - then-branch contains `text` with `id: "error_banner_text"` whose `value` is `error-msg`
  - else-branch is an empty `box` with `id: "error_empty"`
- `for` node with `id: "stock_list"` rendering `stock` items."###,
    golden_rfl: r###"(app InventoryApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F8FAFC" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (color :danger :light "#DC2626" :dark "#F87171")
    (space :sm 8)
    (space :md 16)
    (radius :md 12))

  (record StockItem
    (sku :string)
    (qty :int))

  (enum StockError
    EmptySku
    InvalidQty
    NotFound
    (InsufficientStock :int))

  (fn parse-request [raw-sku :string raw-qty :string] (result StockItem StockError)
    (let [cleaned-sku (upper (trim raw-sku))]
      (if (empty? cleaned-sku)
        (err StockError/EmptySku)
        (match (parse-int (trim raw-qty))
          (case (err _) (err StockError/InvalidQty))
          (case (ok n)
            (if (<= n 0)
              (err StockError/InvalidQty)
              (ok (StockItem :sku cleaned-sku :qty n))))))))

  (fn apply-receive [stock (list StockItem) req StockItem] (list StockItem)
    (if (any? stock (fn [it] (= (. it sku) (. req sku))))
      (map stock (fn [it] (if (= (. it sku) (. req sku)) (with it :qty (+ (. it qty) (. req qty))) it)))
      (append stock req)))

  (fn apply-ship [stock (list StockItem) req StockItem] (result (list StockItem) StockError)
    (match (find stock (fn [it] (= (. it sku) (. req sku))))
      (case none (err StockError/NotFound))
      (case (some found)
        (if (< (. found qty) (. req qty))
          (err (StockError/InsufficientStock (. found qty)))
          (ok (map stock (fn [it] (if (= (. it sku) (. req sku)) (with it :qty (- (. it qty) (. req qty))) it))))))))

  (fn format-stock-error [e StockError] :string
    (match e
      (case StockError/EmptySku "SKU required")
      (case StockError/InvalidQty "Positive integer required")
      (case StockError/NotFound "SKU not found")
      (case (StockError/InsufficientStock avail) (str "Insufficient stock: " avail))))

  (fn total-units [stock (list StockItem)] :int
    (fold stock 0 (fn [acc it] (+ acc (. it qty)))))

  (screen Home
    (state stock (list StockItem)
      [(StockItem :sku "BOLT-10" :qty 25)
       (StockItem :sku "NUT-20" :qty 8)])
    (state sku-input :string "")
    (state qty-input :string "")
    (state error-msg :string "")

    (action receive-stock []
      (match (parse-request sku-input qty-input)
        (case (ok req)
          (do
            (set! stock (apply-receive stock req))
            (set! sku-input "")
            (set! qty-input "")
            (set! error-msg "")))
        (case (err e)
          (set! error-msg (format-stock-error e)))))

    (action ship-stock []
      (match (parse-request sku-input qty-input)
        (case (err e)
          (set! error-msg (format-stock-error e)))
        (case (ok req)
          (match (apply-ship stock req)
            (case (ok next-stock)
              (do
                (set! stock next-stock)
                (set! sku-input "")
                (set! qty-input "")
                (set! error-msg "")))
            (case (err e)
              (set! error-msg (format-stock-error e)))))))

    (view
      (vstack :id "root" :gap :space/md :padding :space/md :bg :color/bg :width 420
        (text :id "units_summary" :value (str "Units: " (total-units stock)) :size 18 :weight :bold :color :color/text)
        (hstack :id "inputs_row" :gap :space/sm
          (text-field :id "sku_field" :placeholder "SKU" :bind sku-input :width 180)
          (text-field :id "qty_field" :placeholder "Qty" :bind qty-input :width 100))
        (hstack :id "buttons_row" :gap :space/sm
          (button :id "receive_btn" :label "Receive" :bg :color/primary :color :color/on-accent :radius :radius/md :on-tap (call receive-stock))
          (button :id "ship_btn" :label "Ship" :bg :color/surface :color :color/text :radius :radius/md :on-tap (call ship-stock)))
        (if :id "error_switch" (not (empty? error-msg))
          (box :id "error_banner" :padding :space/sm :bg :color/surface :radius :radius/md
            (text :id "error_banner_text" :value error-msg :size 14 :color :color/danger))
          (box :id "error_empty" :height 0))
        (vstack :id "stock_box" :gap :space/sm
          (for :id "stock_list" [item stock] :key (. item sku)
            (hstack :id "stock_row" :gap :space/md :padding :space/sm :bg :color/surface :radius :radius/md
              (text :id "row_sku" :value (. item sku) :size 14 :weight :medium :color :color/text :width 180)
              (text :id "row_qty" :value (str (. item qty)) :size 14 :color :color/text))))))))
"###,
};

async fn check_task_2_inventory(rt: &mut Runtime) -> Result<usize, String> {
    let host = MockCapabilityHost::new();
    let mut checks = 0usize;

    assert_eq_val(
        node_string_prop(rt, "units_summary", "value")?,
        "Units: 33".to_string(),
        "initial units_summary",
    )?;
    checks += 1;

    // 1. Empty SKU error
    rt.set_state("sku-input", RuntimeValue::Str("   ".to_string()))
        .map_err(|e| e.to_string())?;
    rt.set_state("qty-input", RuntimeValue::Str("5".to_string()))
        .map_err(|e| e.to_string())?;
    rt.dispatch_action("receive-stock", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "error_banner_text", "value")?,
        "SKU required".to_string(),
        "empty SKU error banner",
    )?;
    checks += 1;

    // 2. Invalid qty ("-3" and "abc")
    rt.set_state("sku-input", RuntimeValue::Str("bolt-10".to_string()))
        .map_err(|e| e.to_string())?;
    rt.set_state("qty-input", RuntimeValue::Str("-3".to_string()))
        .map_err(|e| e.to_string())?;
    rt.dispatch_action("receive-stock", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "error_banner_text", "value")?,
        "Positive integer required".to_string(),
        "negative qty error",
    )?;
    checks += 1;

    // 3. Insufficient stock on NUT-20 (avail 8, ship 12)
    rt.set_state("sku-input", RuntimeValue::Str(" nut-20 ".to_string()))
        .map_err(|e| e.to_string())?;
    rt.set_state("qty-input", RuntimeValue::Str("12".to_string()))
        .map_err(|e| e.to_string())?;
    rt.dispatch_action("ship-stock", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "error_banner_text", "value")?,
        "Insufficient stock: 8".to_string(),
        "insufficient stock payload error",
    )?;
    checks += 1;

    // 4. Unknown SKU on ship
    rt.set_state("sku-input", RuntimeValue::Str("GEAR-99".to_string()))
        .map_err(|e| e.to_string())?;
    rt.set_state("qty-input", RuntimeValue::Str("1".to_string()))
        .map_err(|e| e.to_string())?;
    rt.dispatch_action("ship-stock", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "error_banner_text", "value")?,
        "SKU not found".to_string(),
        "not found error",
    )?;
    checks += 1;

    // 5. Receive new SKU + existing SKU, then valid ship
    rt.set_state("sku-input", RuntimeValue::Str("gear-99".to_string()))
        .map_err(|e| e.to_string())?;
    rt.set_state("qty-input", RuntimeValue::Str("10".to_string()))
        .map_err(|e| e.to_string())?;
    rt.dispatch_action("receive-stock", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert!(
        rt.find_rendered_node("error_empty").is_some(),
        "error banner should clear after valid receive"
    );
    assert_eq_val(
        node_string_prop(rt, "units_summary", "value")?,
        "Units: 43".to_string(),
        "units after receive new SKU",
    )?;
    checks += 2;

    rt.set_state("sku-input", RuntimeValue::Str("BOLT-10".to_string()))
        .map_err(|e| e.to_string())?;
    rt.set_state("qty-input", RuntimeValue::Str("5".to_string()))
        .map_err(|e| e.to_string())?;
    rt.dispatch_action("ship-stock", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "units_summary", "value")?,
        "Units: 38".to_string(),
        "units after valid ship",
    )?;
    checks += 1;

    Ok(checks)
}

// ===========================================================================
// TASK 3: Expense Approval Workflow State Machine & Role Tabs with Node States
// ===========================================================================

const TASK_3_APPROVAL: BenchTask = BenchTask {
    id: "approval_workflow",
    title_ja: "経費申請ワークフロー状態機械アプリ",
    category_ja: "状態機械・権限ガード・UIコンポーネント状態切替",
    starter_rfl: None,
    specification: r###"Build app `ApprovalApp` with screen `Home` implementing a role-gated expense approval state machine.

### Data Model & Screen State
1. Enum `Role`: `Applicant`, `Manager`
2. Enum `ClaimStatus`:
   - `Draft` (no payload)
   - `Pending` (no payload)
   - `Approved` (no payload)
   - `Rejected` (payload `string`: rejection reason)
3. Record `ExpenseClaim`:
   - `id` (`int`), `title` (`string`), `amount` (`int`), `status` (`ClaimStatus`)
4. Screen `Home` states:
   - `role` (`Role`): initial `Role/Applicant`
   - `reject-note` (`string`): initial `""`
   - `claims` (`list<ExpenseClaim>`): initial 3 items:
     - `(id=1, title="Flight", amount=42000, status=ClaimStatus/Draft)`
     - `(id=2, title="Hotel", amount=18000, status=ClaimStatus/Pending)`
     - `(id=3, title="ZeroInvalid", amount=0, status=ClaimStatus/Draft)`

### State Machine Rules (Pure Functions & Actions)
1. Pure function `pending-total(claims: list<ExpenseClaim>) -> int`:
   Sum of `amount` ONLY for claims currently in `ClaimStatus/Pending`.
2. Pure function `approved-total(claims: list<ExpenseClaim>) -> int`:
   Sum of `amount` ONLY for claims currently in `ClaimStatus/Approved`.
3. Pure function `status-label(st: ClaimStatus) -> string`:
   - `Draft` -> `"Draft"`
   - `Pending` -> `"Pending"`
   - `Approved` -> `"Approved"`
   - `Rejected(reason)` -> `(str "Rejected: " reason)`
4. Action `set-role(next: Role)`: set `role` to `next`.
5. Action `submit-claim(target-id: int)`:
   - Allowed ONLY when `role = Role/Applicant`. If `role != Role/Applicant`, leave `claims` unchanged.
   - For the claim with `id = target-id`: transition `status` to `ClaimStatus/Pending` ONLY if `claim.amount > 0` AND `claim.status` is either `ClaimStatus/Draft` or `ClaimStatus/Rejected(_)` (any reason). Otherwise leave that claim unchanged.
6. Action `approve-claim(target-id: int)`:
   - Allowed ONLY when `role = Role/Manager`.
   - For the claim with `id = target-id`: transition `status` to `ClaimStatus/Approved` ONLY if `claim.status` is `ClaimStatus/Pending`.
7. Action `reject-claim(target-id: int)`:
   - Let `reason = trim(reject-note)`.
   - Allowed ONLY when `role = Role/Manager` AND `not(empty?(reason))`.
   - For the claim with `id = target-id`: if `claim.status` is `ClaimStatus/Pending`, transition `status` to `ClaimStatus/Rejected(reason)` and clear `reject-note` to `""`.

### Required UI Nodes on `Home`
- Role switcher buttons using component state overrides (`states` in JSON / `(when :selected ...)` in DSL):
  - `button` with `id: "role_applicant_btn"` calling `set-role` with `Role/Applicant`, defining component state `selected` active when `(= role Role/Applicant)`
  - `button` with `id: "role_manager_btn"` calling `set-role` with `Role/Manager`, defining component state `selected` active when `(= role Role/Manager)`
- `text` with `id: "pending_summary"` whose `value` equals `(str "Pending: " (pending-total claims))`
- `text` with `id: "approved_summary"` whose `value` equals `(str "Approved: " (approved-total claims))`
- `text-field` with `id: "reject_input"` bound to `reject-note`
- `for` node with `id: "claims_list"` rendering `claims` with submit/approve/reject buttons."###,
    golden_rfl: r###"(app ApprovalApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F1F5F9" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (color :danger :light "#DC2626" :dark "#F87171")
    (space :sm 8)
    (space :md 16)
    (radius :md 12))

  (enum Role Applicant Manager)

  (enum ClaimStatus
    Draft
    Pending
    Approved
    (Rejected :string))

  (record ExpenseClaim
    (id :int)
    (title :string)
    (amount :int)
    (status ClaimStatus))

  (fn is-pending? [st ClaimStatus] :bool
    (match st
      (case ClaimStatus/Pending true)
      (case _ false)))

  (fn is-approved? [st ClaimStatus] :bool
    (match st
      (case ClaimStatus/Approved true)
      (case _ false)))

  (fn can-submit-status? [st ClaimStatus] :bool
    (match st
      (case ClaimStatus/Draft true)
      (case (ClaimStatus/Rejected _) true)
      (case _ false)))

  (fn pending-total [claims (list ExpenseClaim)] :int
    (fold claims 0 (fn [acc c] (if (is-pending? (. c status)) (+ acc (. c amount)) acc))))

  (fn approved-total [claims (list ExpenseClaim)] :int
    (fold claims 0 (fn [acc c] (if (is-approved? (. c status)) (+ acc (. c amount)) acc))))

  (fn status-label [st ClaimStatus] :string
    (match st
      (case ClaimStatus/Draft "Draft")
      (case ClaimStatus/Pending "Pending")
      (case ClaimStatus/Approved "Approved")
      (case (ClaimStatus/Rejected reason) (str "Rejected: " reason))))

  (screen Home
    (state role Role Role/Applicant)
    (state reject-note :string "")
    (state claims (list ExpenseClaim)
      [(ExpenseClaim :id 1 :title "Flight" :amount 42000 :status ClaimStatus/Draft)
       (ExpenseClaim :id 2 :title "Hotel" :amount 18000 :status ClaimStatus/Pending)
       (ExpenseClaim :id 3 :title "ZeroInvalid" :amount 0 :status ClaimStatus/Draft)])

    (action set-role [next Role]
      (set! role next))

    (action submit-claim [target-id :int]
      (if (= role Role/Applicant)
        (set! claims
          (map claims
            (fn [c]
              (if (and (= (. c id) target-id) (> (. c amount) 0) (can-submit-status? (. c status)))
                (with c :status ClaimStatus/Pending)
                c))))))

    (action approve-claim [target-id :int]
      (if (= role Role/Manager)
        (set! claims
          (map claims
            (fn [c]
              (if (and (= (. c id) target-id) (is-pending? (. c status)))
                (with c :status ClaimStatus/Approved)
                c))))))

    (action reject-claim [target-id :int]
      (let [reason (trim reject-note)]
        (if (and (= role Role/Manager) (not (empty? reason)))
          (if (any? claims (fn [c] (and (= (. c id) target-id) (is-pending? (. c status)))))
            (do
              (set! claims
                (map claims
                  (fn [c]
                    (if (and (= (. c id) target-id) (is-pending? (. c status)))
                      (with c :status (ClaimStatus/Rejected reason))
                      c))))
              (set! reject-note ""))))))

    (view
      (vstack :id "root" :gap :space/md :padding :space/md :bg :color/bg :width 460
        (hstack :id "role_tabs" :gap :space/sm
          (button :id "role_applicant_btn" :label "Applicant" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call set-role Role/Applicant)
            (when :selected (= role Role/Applicant) :bg :color/primary :color :color/on-accent))
          (button :id "role_manager_btn" :label "Manager" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call set-role Role/Manager)
            (when :selected (= role Role/Manager) :bg :color/primary :color :color/on-accent)))
        (hstack :id "summaries" :gap :space/md
          (text :id "pending_summary" :value (str "Pending: " (pending-total claims)) :size 16 :weight :bold :color :color/text)
          (text :id "approved_summary" :value (str "Approved: " (approved-total claims)) :size 16 :weight :bold :color :color/primary))
        (text-field :id "reject_input" :placeholder "Rejection reason" :bind reject-note :width 420)
        (vstack :id "claims_box" :gap :space/sm
          (for :id "claims_list" [claim claims] :key (. claim id)
            (hstack :id "claim_row" :gap :space/sm :padding :space/sm :bg :color/surface :radius :radius/md
              (text :id "claim_info" :value (str (. claim title) " · " (status-label (. claim status))) :size 14 :color :color/text :width 220)
              (button :id "submit_btn" :label "Submit" :bg :color/primary :color :color/on-accent :on-tap (call submit-claim (. claim id)))
              (button :id "approve_btn" :label "Approve" :bg :color/primary :color :color/on-accent :on-tap (call approve-claim (. claim id)))
              (button :id "reject_btn" :label "Reject" :bg :color/danger :color :color/on-accent :on-tap (call reject-claim (. claim id))))))))))
"###,
};

async fn check_task_3_approval(rt: &mut Runtime) -> Result<usize, String> {
    let host = MockCapabilityHost::new();
    let mut checks = 0usize;

    // 1. Initial role states & totals
    assert_eq_val(
        node_state_active(rt, "role_applicant_btn", "selected")?,
        true,
        "applicant selected initially",
    )?;
    assert_eq_val(
        node_state_active(rt, "role_manager_btn", "selected")?,
        false,
        "manager unselected initially",
    )?;
    assert_eq_val(
        node_string_prop(rt, "pending_summary", "value")?,
        "Pending: 18000".to_string(),
        "initial pending_summary",
    )?;
    checks += 3;

    // 2. Applicant cannot approve claim 2, and cannot submit zero-amount claim 3
    rt.dispatch_action("approve-claim", &[RuntimeValue::Int(2)], &host)
        .await
        .map_err(|e| e.to_string())?;
    rt.dispatch_action("submit-claim", &[RuntimeValue::Int(3)], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "approved_summary", "value")?,
        "Approved: 0".to_string(),
        "applicant cannot approve",
    )?;
    assert_eq_val(
        node_string_prop(rt, "pending_summary", "value")?,
        "Pending: 18000".to_string(),
        "zero amount claim cannot be submitted",
    )?;
    checks += 2;

    // 3. Applicant submits claim 1 (42000) -> Pending becomes 60000
    rt.dispatch_action("submit-claim", &[RuntimeValue::Int(1)], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "pending_summary", "value")?,
        "Pending: 60000".to_string(),
        "pending after submitting claim 1",
    )?;
    checks += 1;

    // 4. Switch to Manager -> role_manager_btn selected
    rt.dispatch_action(
        "set-role",
        &[RuntimeValue::enum_unit("Role", "Manager")],
        &host,
    )
    .await
    .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_state_active(rt, "role_manager_btn", "selected")?,
        true,
        "manager selected after set-role",
    )?;
    checks += 1;

    // 5. Manager approves claim 2 (18000) & rejects claim 1 (42000) with reason "Missing receipt"
    rt.dispatch_action("approve-claim", &[RuntimeValue::Int(2)], &host)
        .await
        .map_err(|e| e.to_string())?;
    rt.set_state(
        "reject-note",
        RuntimeValue::Str("  Missing receipt  ".to_string()),
    )
    .map_err(|e| e.to_string())?;
    rt.dispatch_action("reject-claim", &[RuntimeValue::Int(1)], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "approved_summary", "value")?,
        "Approved: 18000".to_string(),
        "approved after manager approval",
    )?;
    assert_eq_val(
        node_string_prop(rt, "pending_summary", "value")?,
        "Pending: 0".to_string(),
        "pending after approve+reject",
    )?;
    checks += 2;

    // 6. Switch back to Applicant and resubmit rejected claim 1 -> Pending: 42000
    rt.dispatch_action(
        "set-role",
        &[RuntimeValue::enum_unit("Role", "Applicant")],
        &host,
    )
    .await
    .map_err(|e| e.to_string())?;
    rt.dispatch_action("submit-claim", &[RuntimeValue::Int(1)], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "pending_summary", "value")?,
        "Pending: 42000".to_string(),
        "rejected claim resubmitted by applicant",
    )?;
    checks += 1;

    Ok(checks)
}

// ===========================================================================
// TASK 4: SLA Analytics, Urgency Scoring, Search & Pagination Pipeline
// ===========================================================================

const TASK_4_SLA: BenchTask = BenchTask {
    id: "sla_analytics",
    title_ja: "サポートチケットSLA分析・ページングアプリ",
    category_ja: "高階関数パイプライン・ソート・ページネーション",
    starter_rfl: None,
    specification: r###"Build app `SlaDashboardApp` with screen `Home` implementing client-side SLA breach detection, urgency scoring, search filtering, sorting, and pagination (page size = 2).

### Data Model & Screen State
1. Record `Ticket`:
   - `id` (`int`), `title` (`string`), `severity` (`int`: 1..4), `elapsed-hours` (`int`), `resolved` (`bool`)
2. Screen `Home` states:
   - `tickets` (`list<Ticket>`): initial 5 items:
     - `(id=1, title="Login outage", severity=4, elapsed-hours=6, resolved=false)`
     - `(id=2, title="CSV export slow", severity=2, elapsed-hours=10, resolved=false)`
     - `(id=3, title="Billing webhook fail", severity=3, elapsed-hours=15, resolved=false)`
     - `(id=4, title="Typo in footer", severity=1, elapsed-hours=80, resolved=true)`
     - `(id=5, title="Billing retry timeout", severity=4, elapsed-hours=2, resolved=false)`
   - `search` (`string`): initial `""`
   - `open-only` (`bool`): initial `true`
   - `page` (`int`): initial `0` (0-indexed, 2 items per page)

### Pure Functions
1. `sla-limit-hours(severity: int) -> int`:
   - `severity >= 4` -> `4`
   - `severity = 3` -> `12`
   - `severity = 2` -> `24`
   - otherwise -> `72`
2. `is-breached(t: Ticket) -> bool`:
   `not(t.resolved)` AND `t.elapsed-hours > sla-limit-hours(t.severity)`.
3. `urgency-score(t: Ticket) -> int`:
   - If `t.resolved` is `true`, return `0`.
   - Else return `(t.severity * 100) + (t.elapsed-hours * (if (is-breached t) 5 2))`.
4. `filtered-tickets(tickets: list<Ticket>, search: string, open-only: bool) -> list<Ticket>`:
   - Let `q = lower(trim(search))`.
   - Keep tickets where:
     - (`not(open-only)` OR `not(t.resolved)`)
     - AND (`empty?(q)` OR `contains?(lower(t.title), q)`)
   - Sort the filtered list in descending order of `urgency-score` (`sort-by-desc`).
5. `total-pages(total-items: int) -> int`:
   With page size `2`: if `total-items <= 0` return `1`, else `((total-items + 1) / 2)`.
6. `page-slice(items: list<Ticket>, page: int) -> list<Ticket>`:
   `take(drop(items, page * 2), 2)`.
7. `breached-count(tickets: list<Ticket>) -> int`:
   Count of all tickets in `tickets` where `is-breached(t)` is `true`.

### Actions on `Home`
1. `toggle-open-only()`: flip `open-only` (`not(open-only)`) and reset `page` to `0`.
2. `set-search(q: string)`: set `search` to `q` and reset `page` to `0`.
3. `next-page()`:
   Let `max-p = total-pages(len(filtered-tickets(tickets, search, open-only))) - 1`.
   Set `page` to `min(page + 1, max-p)`.
4. `prev-page()`:
   Set `page` to `max(page - 1, 0)`.
5. `resolve-ticket(target-id: int)`:
   Mark the ticket with `id = target-id` as `resolved = true`, and clamp `page` to `min(page, total-pages(len(next-filtered)) - 1)` so `page` never exceeds the last valid page.

### Required UI Nodes on `Home`
- `text` with `id: "breach_summary"` whose `value` equals `(str "Breached: " (breached-count tickets))`
- `text` with `id: "page_indicator"` whose `value` equals `(str "Page " (+ page 1) "/" (total-pages (len (filtered-tickets tickets search open-only))))`
- `button` with `id: "toggle_open_btn"` calling `toggle-open-only`
- `button` with `id: "prev_page_btn"` calling `prev-page`
- `button` with `id: "next_page_btn"` calling `next-page`
- `for` node with `id: "ticket_page_list"` iterating over `(page-slice (filtered-tickets tickets search open-only) page)` (key `ticket.id`) with a child container rendering each ticket's title and a resolve button calling `resolve-ticket`."###,
    golden_rfl: r###"(app SlaDashboardApp
  (tokens
    (color :bg :light "#FFFFFF" :dark "#0F172A")
    (color :surface :light "#F8FAFC" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (color :danger :light "#DC2626" :dark "#F87171")
    (space :sm 8)
    (space :md 16)
    (radius :md 12))

  (record Ticket
    (id :int)
    (title :string)
    (severity :int)
    (elapsed-hours :int)
    (resolved :bool))

  (fn sla-limit-hours [severity :int] :int
    (if (>= severity 4)
      4
      (if (= severity 3)
        12
        (if (= severity 2)
          24
          72))))

  (fn is-breached [t Ticket] :bool
    (and (not (. t resolved))
         (> (. t elapsed-hours) (sla-limit-hours (. t severity)))))

  (fn urgency-score [t Ticket] :int
    (if (. t resolved)
      0
      (+ (* (. t severity) 100)
         (* (. t elapsed-hours) (if (is-breached t) 5 2)))))

  (fn filtered-tickets [tickets (list Ticket) search :string open-only :bool] (list Ticket)
    (let [q (lower (trim search))
          matched (filter tickets
                    (fn [t]
                      (and (or (not open-only) (not (. t resolved)))
                           (or (empty? q) (contains? (lower (. t title)) q)))))]
      (sort-by-desc matched (fn [t] (urgency-score t)))))

  (fn total-pages [total-items :int] :int
    (if (<= total-items 0)
      1
      (/ (+ total-items 1) 2)))

  (fn page-slice [items (list Ticket) page :int] (list Ticket)
    (take (drop items (* page 2)) 2))

  (fn breached-count [tickets (list Ticket)] :int
    (len (filter tickets (fn [t] (is-breached t)))))

  (screen Home
    (state tickets (list Ticket)
      [(Ticket :id 1 :title "Login outage" :severity 4 :elapsed-hours 6 :resolved false)
       (Ticket :id 2 :title "CSV export slow" :severity 2 :elapsed-hours 10 :resolved false)
       (Ticket :id 3 :title "Billing webhook fail" :severity 3 :elapsed-hours 15 :resolved false)
       (Ticket :id 4 :title "Typo in footer" :severity 1 :elapsed-hours 80 :resolved true)
       (Ticket :id 5 :title "Billing retry timeout" :severity 4 :elapsed-hours 2 :resolved false)])
    (state search :string "")
    (state open-only :bool true)
    (state page :int 0)

    (action toggle-open-only []
      (do
        (set! open-only (not open-only))
        (set! page 0)))

    (action set-search [q :string]
      (do
        (set! search q)
        (set! page 0)))

    (action next-page []
      (let [max-p (- (total-pages (len (filtered-tickets tickets search open-only))) 1)]
        (set! page (min (+ page 1) max-p))))

    (action prev-page []
      (set! page (max (- page 1) 0)))

    (action resolve-ticket [target-id :int]
      (let [next-tickets (map tickets (fn [t] (if (= (. t id) target-id) (with t :resolved true) t)))
            max-p (- (total-pages (len (filtered-tickets next-tickets search open-only))) 1)]
        (do
          (set! tickets next-tickets)
          (set! page (min page max-p)))))

    (view
      (vstack :id "root" :gap :space/md :padding :space/md :bg :color/bg :width 460
        (hstack :id "top_bar" :gap :space/md
          (text :id "breach_summary" :value (str "Breached: " (breached-count tickets)) :size 16 :weight :bold :color :color/danger)
          (text :id "page_indicator" :value (str "Page " (+ page 1) "/" (total-pages (len (filtered-tickets tickets search open-only)))) :size 14 :color :color/text))
        (hstack :id "controls" :gap :space/sm
          (button :id "toggle_open_btn" :label (if open-only "Open Only" "All Tickets") :bg :color/surface :color :color/text :radius :radius/md :on-tap (call toggle-open-only))
          (button :id "prev_page_btn" :label "Prev" :bg :color/surface :color :color/text :radius :radius/md :on-tap (call prev-page))
          (button :id "next_page_btn" :label "Next" :bg :color/primary :color :color/on-accent :radius :radius/md :on-tap (call next-page)))
        (vstack :id "list_area" :gap :space/sm
          (for :id "ticket_page_list" [ticket (page-slice (filtered-tickets tickets search open-only) page)] :key (. ticket id)
            (hstack :id "ticket_row" :gap :space/sm :padding :space/sm :bg :color/surface :radius :radius/md
              (text :id "ticket_title" :value (str (. ticket title) " [" (urgency-score ticket) "]") :size 14 :color :color/text :width 280)
              (button :id "resolve_btn" :label "Resolve" :bg :color/primary :color :color/on-accent :radius :radius/md :on-tap (call resolve-ticket (. ticket id))))))))))
"###,
};

async fn check_task_4_sla(rt: &mut Runtime) -> Result<usize, String> {
    let host = MockCapabilityHost::new();
    let mut checks = 0usize;

    // Breached: id=1 (sev4, 6>4) and id=3 (sev3, 15>12). id=4 is resolved, id=2 (10<=24), id=5 (2<=4) -> 2 breached.
    assert_eq_val(
        node_string_prop(rt, "breach_summary", "value")?,
        "Breached: 2".to_string(),
        "initial breach_summary",
    )?;
    // Open tickets = 4 -> 2 pages (Page 1/2)
    assert_eq_val(
        node_string_prop(rt, "page_indicator", "value")?,
        "Page 1/2".to_string(),
        "initial page_indicator",
    )?;
    checks += 2;

    // Verify urgency-score directly on ticket 1 (400 + 6*5 = 430) & ticket 5 (400 + 2*2 = 404) & ticket 3 (300 + 15*5 = 375)
    let mut t1_fields = BTreeMap::new();
    t1_fields.insert("id".to_string(), RuntimeValue::Int(1));
    t1_fields.insert(
        "title".to_string(),
        RuntimeValue::Str("Login outage".to_string()),
    );
    t1_fields.insert("severity".to_string(), RuntimeValue::Int(4));
    t1_fields.insert("elapsed-hours".to_string(), RuntimeValue::Int(6));
    t1_fields.insert("resolved".to_string(), RuntimeValue::Bool(false));
    let score1 = rt
        .call_function(
            "urgency-score",
            &[RuntimeValue::record("Ticket", t1_fields)],
        )
        .map_err(|e| format!("call urgency-score: {e}"))?;
    assert_eq_val(score1, RuntimeValue::Int(430), "urgency-score ticket 1")?;
    checks += 1;

    // Pagination: advance to page 2, verify boundary clamp on extra next-page
    rt.dispatch_action("next-page", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    rt.dispatch_action("next-page", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "page_indicator", "value")?,
        "Page 2/2".to_string(),
        "clamped next-page",
    )?;
    checks += 1;

    // Resolving 2 open tickets drops open count from 4 -> 2 (1 page), so page must clamp from 1 -> 0 ("Page 1/1")
    rt.dispatch_action("resolve-ticket", &[RuntimeValue::Int(1)], &host)
        .await
        .map_err(|e| e.to_string())?;
    rt.dispatch_action("resolve-ticket", &[RuntimeValue::Int(3)], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "breach_summary", "value")?,
        "Breached: 0".to_string(),
        "breach count after resolving breached tickets",
    )?;
    assert_eq_val(
        node_string_prop(rt, "page_indicator", "value")?,
        "Page 1/1".to_string(),
        "page clamped to 1/1 after items shrink",
    )?;
    checks += 2;

    // Toggle open-only -> false shows all 5 tickets -> Page 1/3; search "billing" -> 2 tickets -> Page 1/1
    rt.dispatch_action("toggle-open-only", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "page_indicator", "value")?,
        "Page 1/3".to_string(),
        "all tickets 5 -> 3 pages",
    )?;
    rt.dispatch_action(
        "set-search",
        &[RuntimeValue::Str("  BILLING ".to_string())],
        &host,
    )
    .await
    .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "page_indicator", "value")?,
        "Page 1/1".to_string(),
        "search billing -> 2 items -> 1 page",
    )?;
    checks += 2;

    Ok(checks)
}

// ===========================================================================
// TASK 5: Extending an Existing Large CRM Pipeline Application
// ===========================================================================

const CRM_STARTER_RFL: &str = r###"(app CrmPipelineApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :muted :light "#64748B" :dark "#94A3B8")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (color :warning :light "#D97706" :dark "#FBBF24")
    (color :success :light "#16A34A" :dark "#4ADE80")
    (space :sm 8)
    (space :md 16)
    (space :lg 24)
    (radius :md 12))

  (enum AccountTier Standard Gold Platinum)
  (enum DealStage Lead Proposal Negotiation Won Lost)
  (enum StageFilter All ActiveOnly WonOnly)

  (record Deal
    (id :int)
    (account :string)
    (tier AccountTier)
    (amount :int)
    (stage DealStage)
    (stalled-days :int)
    (escalated :bool))

  (fn is-active-stage [st DealStage] :bool
    (match st
      (case DealStage/Lead true)
      (case DealStage/Proposal true)
      (case DealStage/Negotiation true)
      (case _ false)))

  (fn stage-label [st DealStage] :string
    (match st
      (case DealStage/Lead "Lead")
      (case DealStage/Proposal "Proposal")
      (case DealStage/Negotiation "Negotiation")
      (case DealStage/Won "Won")
      (case DealStage/Lost "Lost")))

  (fn tier-label [tier AccountTier] :string
    (match tier
      (case AccountTier/Standard "Standard")
      (case AccountTier/Gold "Gold")
      (case AccountTier/Platinum "Platinum")))

  (fn filter-deals [deals (list Deal) active-filter StageFilter query :string] (list Deal)
    (let [q (lower (trim query))
          by-stage (match active-filter
                     (case StageFilter/All deals)
                     (case StageFilter/ActiveOnly (filter deals (fn [d] (is-active-stage (. d stage)))))
                     (case StageFilter/WonOnly (filter deals (fn [d] (= (. d stage) DealStage/Won)))))]
      (sort-by-desc
        (filter by-stage (fn [d] (or (empty? q) (contains? (lower (. d account)) q))))
        (fn [d] (. d amount)))))

  (fn won-revenue [deals (list Deal)] :int
    (fold deals 0 (fn [acc d] (if (= (. d stage) DealStage/Won) (+ acc (. d amount)) acc))))

  (fn advance-stage [st DealStage] DealStage
    (match st
      (case DealStage/Lead DealStage/Proposal)
      (case DealStage/Proposal DealStage/Negotiation)
      (case DealStage/Negotiation DealStage/Won)
      (case other other)))

  (screen Home
    (state deals (list Deal)
      [(Deal :id 1 :account "Acme Logistics" :tier AccountTier/Platinum :amount 120000 :stage DealStage/Negotiation :stalled-days 18 :escalated false)
       (Deal :id 2 :account "Beta Retail" :tier AccountTier/Standard :amount 40000 :stage DealStage/Lead :stalled-days 25 :escalated false)
       (Deal :id 3 :account "Crown Medical" :tier AccountTier/Gold :amount 80000 :stage DealStage/Proposal :stalled-days 15 :escalated false)
       (Deal :id 4 :account "Delta Studio" :tier AccountTier/Gold :amount 50000 :stage DealStage/Won :stalled-days 0 :escalated false)])
    (state active-filter StageFilter StageFilter/All)
    (state query :string "")
    (state quota :int 180000)

    (action set-filter [next StageFilter]
      (set! active-filter next))

    (action advance-deal [target-id :int]
      (set! deals
        (map deals
          (fn [d]
            (if (= (. d id) target-id)
              (with d :stage (advance-stage (. d stage)) :stalled-days 0)
              d)))))

    (action mark-lost [target-id :int]
      (set! deals
        (map deals
          (fn [d]
            (if (= (. d id) target-id)
              (with d :stage DealStage/Lost :stalled-days 0)
              d)))))

    (view
      (vstack :id "crm_root" :gap :space/md :padding :space/lg :bg :color/bg :width 520
        (hstack :id "crm_header" :gap :space/md
          (text :id "crm_title" :value "CRM Pipeline" :size 22 :weight :bold :color :color/text)
          (text :id "won_summary" :value (str "Won: " (won-revenue deals)) :size 16 :weight :semibold :color :color/success))
        (text-field :id "search_input" :placeholder "Filter accounts" :bind query :width 472)
        (hstack :id "filter_tabs" :gap :space/sm
          (button :id "tab_all" :label "All" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call set-filter StageFilter/All)
            (when :selected (= active-filter StageFilter/All) :bg :color/primary :color :color/on-accent))
          (button :id "tab_active" :label "Active" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call set-filter StageFilter/ActiveOnly)
            (when :selected (= active-filter StageFilter/ActiveOnly) :bg :color/primary :color :color/on-accent))
          (button :id "tab_won" :label "Won" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call set-filter StageFilter/WonOnly)
            (when :selected (= active-filter StageFilter/WonOnly) :bg :color/primary :color :color/on-accent)))
        (vstack :id "deals_section" :gap :space/sm
          (for :id "deals_list" [deal (filter-deals deals active-filter query)] :key (. deal id)
            (hstack :id "deal_row" :gap :space/sm :padding :space/md :bg :color/surface :radius :radius/md
              (text :id "deal_name" :value (str (. deal account) " · " (tier-label (. deal tier)) " · " (stage-label (. deal stage)))
                    :size 14 :color :color/text :width 280)
              (button :id "advance_btn" :label "Advance" :bg :color/primary :color :color/on-accent :radius :radius/md
                      :on-tap (call advance-deal (. deal id)))
              (button :id "lost_btn" :label "Lost" :bg :color/bg :color :color/muted :radius :radius/md
                      :on-tap (call mark-lost (. deal id))))))))))
"###;

const TASK_5_CRM_EXT: BenchTask = BenchTask {
    id: "crm_feature_extension",
    title_ja: "既存CRM受注管理アプリへの売上予測・一括エスカレーション機能追加",
    category_ja: "既存中規模アプリの読解・非破壊機能拡張",
    starter_rfl: Some(CRM_STARTER_RFL),
    specification: r###"Extend the existing `CrmPipelineApp` below WITHOUT breaking any existing records, enums, states, functions, actions, or UI node IDs.

### New Features to Add
1. **Pure Function `deal-weighted-value(d: Deal) -> int`**:
   - Base stage probability percentage (`prob`):
     - `Won` -> `100`
     - `Lost` -> `0`
     - `Negotiation` -> `70`
     - `Proposal` -> `40`
     - `Lead` -> `15`
   - Tier bonus added to `prob` **ONLY for active stages** (`Lead`, `Proposal`, `Negotiation`; do NOT add bonus to `Won` or `Lost`):
     - `Platinum` -> `+10`
     - `Gold` -> `+5`
     - `Standard` -> `+0`
   - Stalled penalty subtracted from effective probability **ONLY for active stages** when `d.stalled-days >= 14` AND `not(d.escalated)`:
     - subtract `10` (clamp effective probability to `[0, 100]`).
     - Note: once a deal has `escalated = true`, the stalled penalty is NO LONGER subtracted!
   - Return integer division `(d.amount * effective_prob) / 100`.
2. **Pure Function `weighted-pipeline(deals: list<Deal>) -> int`**:
   Sum of `deal-weighted-value(d)` across all deals in `deals`.
3. **Pure Function `quota-attainment-pct(deals: list<Deal>, quota: int) -> int`**:
   If `quota <= 0` return `0`, else integer division `(weighted-pipeline(deals) * 100) / quota`.
4. **Pure Function `escalated-count(deals: list<Deal>) -> int`**:
   Count of deals in `deals` where `d.escalated` is `true` AND `is-active-stage(d.stage)` is `true`.
5. **Action `escalate-stalled(min-amount: int)` on `Home`**:
   Update `deals`: for every deal where `is-active-stage(d.stage)` AND `d.stalled-days >= 14` AND `d.amount >= min-amount`, set `escalated` to `true` (leave other deals unchanged).
6. **New UI Elements on `Home` (keep all existing node IDs such as `won_summary`, `tab_all`, `tab_active`, `tab_won`, `deals_list`)**:
   - `text` with `id: "forecast_summary"` whose `value` equals `(str "Forecast: " (weighted-pipeline deals) " (" (quota-attainment-pct deals quota) "%)")`
   - `text` with `id: "escalated_summary"` whose `value` equals `(str "Escalated: " (escalated-count deals))`
   - `button` with `id: "escalate_high_btn"` calling `escalate-stalled` with argument `50000`."###,
    golden_rfl: r###"(app CrmPipelineApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :muted :light "#64748B" :dark "#94A3B8")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (color :warning :light "#D97706" :dark "#FBBF24")
    (color :success :light "#16A34A" :dark "#4ADE80")
    (space :sm 8)
    (space :md 16)
    (space :lg 24)
    (radius :md 12))

  (enum AccountTier Standard Gold Platinum)
  (enum DealStage Lead Proposal Negotiation Won Lost)
  (enum StageFilter All ActiveOnly WonOnly)

  (record Deal
    (id :int)
    (account :string)
    (tier AccountTier)
    (amount :int)
    (stage DealStage)
    (stalled-days :int)
    (escalated :bool))

  (fn is-active-stage [st DealStage] :bool
    (match st
      (case DealStage/Lead true)
      (case DealStage/Proposal true)
      (case DealStage/Negotiation true)
      (case _ false)))

  (fn stage-label [st DealStage] :string
    (match st
      (case DealStage/Lead "Lead")
      (case DealStage/Proposal "Proposal")
      (case DealStage/Negotiation "Negotiation")
      (case DealStage/Won "Won")
      (case DealStage/Lost "Lost")))

  (fn tier-label [tier AccountTier] :string
    (match tier
      (case AccountTier/Standard "Standard")
      (case AccountTier/Gold "Gold")
      (case AccountTier/Platinum "Platinum")))

  (fn filter-deals [deals (list Deal) active-filter StageFilter query :string] (list Deal)
    (let [q (lower (trim query))
          by-stage (match active-filter
                     (case StageFilter/All deals)
                     (case StageFilter/ActiveOnly (filter deals (fn [d] (is-active-stage (. d stage)))))
                     (case StageFilter/WonOnly (filter deals (fn [d] (= (. d stage) DealStage/Won)))))]
      (sort-by-desc
        (filter by-stage (fn [d] (or (empty? q) (contains? (lower (. d account)) q))))
        (fn [d] (. d amount)))))

  (fn won-revenue [deals (list Deal)] :int
    (fold deals 0 (fn [acc d] (if (= (. d stage) DealStage/Won) (+ acc (. d amount)) acc))))

  (fn advance-stage [st DealStage] DealStage
    (match st
      (case DealStage/Lead DealStage/Proposal)
      (case DealStage/Proposal DealStage/Negotiation)
      (case DealStage/Negotiation DealStage/Won)
      (case other other)))

  (fn deal-weighted-value [d Deal] :int
    (let [base-prob (match (. d stage)
                      (case DealStage/Won 100)
                      (case DealStage/Lost 0)
                      (case DealStage/Negotiation 70)
                      (case DealStage/Proposal 40)
                      (case DealStage/Lead 15))
          active (is-active-stage (. d stage))
          tier-bonus (if active
                       (match (. d tier)
                         (case AccountTier/Platinum 10)
                         (case AccountTier/Gold 5)
                         (case AccountTier/Standard 0))
                       0)
          penalty (if (and active (>= (. d stalled-days) 14) (not (. d escalated))) 10 0)
          eff-prob (clamp (- (+ base-prob tier-bonus) penalty) 0 100)]
      (/ (* (. d amount) eff-prob) 100)))

  (fn weighted-pipeline [deals (list Deal)] :int
    (fold deals 0 (fn [acc d] (+ acc (deal-weighted-value d)))))

  (fn quota-attainment-pct [deals (list Deal) quota :int] :int
    (if (<= quota 0)
      0
      (/ (* (weighted-pipeline deals) 100) quota)))

  (fn escalated-count [deals (list Deal)] :int
    (len (filter deals (fn [d] (and (. d escalated) (is-active-stage (. d stage)))))))

  (screen Home
    (state deals (list Deal)
      [(Deal :id 1 :account "Acme Logistics" :tier AccountTier/Platinum :amount 120000 :stage DealStage/Negotiation :stalled-days 18 :escalated false)
       (Deal :id 2 :account "Beta Retail" :tier AccountTier/Standard :amount 40000 :stage DealStage/Lead :stalled-days 25 :escalated false)
       (Deal :id 3 :account "Crown Medical" :tier AccountTier/Gold :amount 80000 :stage DealStage/Proposal :stalled-days 15 :escalated false)
       (Deal :id 4 :account "Delta Studio" :tier AccountTier/Gold :amount 50000 :stage DealStage/Won :stalled-days 0 :escalated false)])
    (state active-filter StageFilter StageFilter/All)
    (state query :string "")
    (state quota :int 180000)

    (action set-filter [next StageFilter]
      (set! active-filter next))

    (action advance-deal [target-id :int]
      (set! deals
        (map deals
          (fn [d]
            (if (= (. d id) target-id)
              (with d :stage (advance-stage (. d stage)) :stalled-days 0)
              d)))))

    (action mark-lost [target-id :int]
      (set! deals
        (map deals
          (fn [d]
            (if (= (. d id) target-id)
              (with d :stage DealStage/Lost :stalled-days 0)
              d)))))

    (action escalate-stalled [min-amount :int]
      (set! deals
        (map deals
          (fn [d]
            (if (and (is-active-stage (. d stage)) (>= (. d stalled-days) 14) (>= (. d amount) min-amount))
              (with d :escalated true)
              d)))))

    (view
      (vstack :id "crm_root" :gap :space/md :padding :space/lg :bg :color/bg :width 520
        (hstack :id "crm_header" :gap :space/md
          (text :id "crm_title" :value "CRM Pipeline" :size 22 :weight :bold :color :color/text)
          (text :id "won_summary" :value (str "Won: " (won-revenue deals)) :size 16 :weight :semibold :color :color/success))
        (hstack :id "forecast_bar" :gap :space/md
          (text :id "forecast_summary" :value (str "Forecast: " (weighted-pipeline deals) " (" (quota-attainment-pct deals quota) "%)")
                :size 15 :weight :medium :color :color/primary)
          (text :id "escalated_summary" :value (str "Escalated: " (escalated-count deals))
                :size 15 :color :color/warning)
          (button :id "escalate_high_btn" :label "Escalate 50k+" :bg :color/warning :color :color/on-accent :radius :radius/md
                  :on-tap (call escalate-stalled 50000)))
        (text-field :id "search_input" :placeholder "Filter accounts" :bind query :width 472)
        (hstack :id "filter_tabs" :gap :space/sm
          (button :id "tab_all" :label "All" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call set-filter StageFilter/All)
            (when :selected (= active-filter StageFilter/All) :bg :color/primary :color :color/on-accent))
          (button :id "tab_active" :label "Active" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call set-filter StageFilter/ActiveOnly)
            (when :selected (= active-filter StageFilter/ActiveOnly) :bg :color/primary :color :color/on-accent))
          (button :id "tab_won" :label "Won" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call set-filter StageFilter/WonOnly)
            (when :selected (= active-filter StageFilter/WonOnly) :bg :color/primary :color :color/on-accent)))
        (vstack :id "deals_section" :gap :space/sm
          (for :id "deals_list" [deal (filter-deals deals active-filter query)] :key (. deal id)
            (hstack :id "deal_row" :gap :space/sm :padding :space/md :bg :color/surface :radius :radius/md
              (text :id "deal_name" :value (str (. deal account) " · " (tier-label (. deal tier)) " · " (stage-label (. deal stage)))
                    :size 14 :color :color/text :width 280)
              (button :id "advance_btn" :label "Advance" :bg :color/primary :color :color/on-accent :radius :radius/md
                      :on-tap (call advance-deal (. deal id)))
              (button :id "lost_btn" :label "Lost" :bg :color/bg :color :color/muted :radius :radius/md
                      :on-tap (call mark-lost (. deal id))))))))))
"###,
};

async fn check_task_5_crm(rt: &mut Runtime) -> Result<usize, String> {
    let host = MockCapabilityHost::new();
    let mut checks = 0usize;

    // Initial weighted values:
    // Deal 1 (120000, Negotiation=70, Platinum=+10, stalled 18>=14 -> -10 => 70%) = 84000
    // Deal 2 (40000, Lead=15, Standard=+0, stalled 25>=14 -> -10 => 5%) = 2000
    // Deal 3 (80000, Proposal=40, Gold=+5, stalled 15>=14 -> -10 => 35%) = 28000
    // Deal 4 (50000, Won=100, no tier bonus, no penalty => 100%) = 50000
    // Total weighted = 164000. Attainment = (164000 * 100) / 180000 = 91%.
    assert_eq_val(
        node_string_prop(rt, "won_summary", "value")?,
        "Won: 50000".to_string(),
        "regression won_summary",
    )?;
    assert_eq_val(
        node_string_prop(rt, "forecast_summary", "value")?,
        "Forecast: 164000 (91%)".to_string(),
        "initial forecast_summary",
    )?;
    assert_eq_val(
        node_string_prop(rt, "escalated_summary", "value")?,
        "Escalated: 0".to_string(),
        "initial escalated_summary",
    )?;
    checks += 3;

    // Escalate stalled deals >= 50000: Deal 1 (120k) & Deal 3 (80k) become escalated=true; Deal 2 (40k) stays false.
    // Deal 1 jumps 70%->80% (+12000 = 96000), Deal 3 jumps 35%->45% (+8000 = 36000).
    // Total weighted = 96000 + 2000 + 36000 + 50000 = 184000 -> (184000*100)/180000 = 102%.
    rt.dispatch_action("escalate-stalled", &[RuntimeValue::Int(50000)], &host)
        .await
        .map_err(|e| format!("escalate-stalled: {e}"))?;
    assert_eq_val(
        node_string_prop(rt, "escalated_summary", "value")?,
        "Escalated: 2".to_string(),
        "escalated_summary after escalate-stalled(50000)",
    )?;
    assert_eq_val(
        node_string_prop(rt, "forecast_summary", "value")?,
        "Forecast: 184000 (102%)".to_string(),
        "forecast_summary after escalate-stalled(50000)",
    )?;
    checks += 2;

    // Advance Deal 1 (Negotiation -> Won): Won revenue becomes 50000 + 120000 = 170000!
    // Escalated active count drops from 2 -> 1 (since Deal 1 is now Won, not active).
    // Deal 1 value goes 96000 -> 120000 (+24000 => 208000, 115%).
    rt.dispatch_action("advance-deal", &[RuntimeValue::Int(1)], &host)
        .await
        .map_err(|e| format!("advance-deal regression: {e}"))?;
    assert_eq_val(
        node_string_prop(rt, "won_summary", "value")?,
        "Won: 170000".to_string(),
        "won_summary after advancing Deal 1",
    )?;
    assert_eq_val(
        node_string_prop(rt, "escalated_summary", "value")?,
        "Escalated: 1".to_string(),
        "escalated_summary excludes non-active Won deals",
    )?;
    assert_eq_val(
        node_string_prop(rt, "forecast_summary", "value")?,
        "Forecast: 208000 (115%)".to_string(),
        "forecast_summary after advancing Deal 1 to Won",
    )?;
    checks += 3;

    // Filter tab regression check
    rt.dispatch_action(
        "set-filter",
        &[RuntimeValue::enum_unit("StageFilter", "ActiveOnly")],
        &host,
    )
    .await
    .map_err(|e| format!("set-filter regression: {e}"))?;
    assert_eq_val(
        node_state_active(rt, "tab_active", "selected")?,
        true,
        "tab_active selected state regression",
    )?;
    checks += 1;

    Ok(checks)
}

// ===========================================================================
// TASK 6: Enterprise Subscription Proration & Credit Limit Simulator (Natural-Language Spec, Deep UI)
// ===========================================================================

const TASK_6_SUBSCRIPTION: BenchTask = BenchTask {
    id: "subscription_proration",
    title_ja: "B2Bサブスクリプション契約変更・日割り精算・与信審査ダッシュボード",
    category_ja: "自然言語業務仕様・多段ドメイン計算・深いUI階層",
    starter_rfl: None,
    specification: r###"法人向けSaaSの契約変更・日割り精算・与信枠チェックを行う画面 `Home` を持つアプリ `SubscriptionApp` を実装してください。擬似コードではなく以下の業務ルールから自分で型・関数・アクション・UIツリーを組み立ててください。

### 1. データ型と初期状態
- 列挙型 `PlanTier`: `Starter`, `Growth`, `Enterprise` の3種類
- レコード `Addon`:
  - `code` (文字列), `label` (文字列), `monthly-fee` (整数), `enabled` (真偽値), `enterprise-only` (真偽値)
- 画面 `Home` の状態:
  - `current-plan` (`PlanTier`): 初期値 `Growth`
  - `target-plan` (`PlanTier`): 初期値 `Enterprise`
  - `current-seats` (整数): 初期値 `12`
  - `target-seats` (整数): 初期値 `20`
  - `remaining-days` (整数): 初期値 `15` (請求サイクルは常に30日固定)
  - `credit-balance` (整数): 初期値 `25000` (前受クレジット残高)
  - `credit-limit` (整数): 初期値 `120000` (1回の精算での与信上限額)
  - `addons` (`Addon` のリスト): 初期値は以下の3件
    1. `code="SSO"`, `label="SAML SSO"`, `monthly-fee=18000`, `enabled=true`, `enterprise-only=false`
    2. `code="AUDIT"`, `label="Audit Log"`, `monthly-fee=30000`, `enabled=true`, `enterprise-only=true`
    3. `code="AI"`, `label="AI Copilot"`, `monthly-fee=24000`, `enabled=false`, `enterprise-only=false`
  - `status-banner` (文字列): 初期値 `""`

### 2. 月額料金と日割り精算の業務ルール
1. **プラン別の基本料金とシート単価**:
   - `Starter`: 基本料金 `15000`、含まれる無料シート数 `5`、超過1シートあたり `2000`
   - `Growth`: 基本料金 `45000`、含まれる無料シート数 `10`、超過1シートあたり `3500`
   - `Enterprise`: 基本料金 `120000`、含まれる無料シート数 `25`、超過1シートあたり `5000`
   - ※ シート数が無料シート数以下の場合、超過シート料金は `0` になります。
2. **アドオン月額合計**:
   - 指定したプランに対して有効なアドオンのみの `monthly-fee` 合計を計算します。
   - `enabled` が真であっても、`enterprise-only` が真のアドオンはプランが `Enterprise` のときだけ有効として加算し、`Starter` や `Growth` では加算しません。
3. **契約月額の計算**:
   - 現行契約の月額 = `current-plan` と `current-seats` のプラン料金 + `current-plan` で有効なアドオン合計
   - 変更後契約の月額 = `target-plan` と `target-seats` のプラン料金 + `target-plan` で有効なアドオン合計
4. **日割り差額 (Proration Delta)**:
   - 月額差額 `monthly-diff` = 変更後契約の月額 - 現行契約の月額
   - 日割り差額 = `(monthly-diff * remaining-days) / 30` (整数除算)
   - 日割り差額が正の場合: 追加請求発生。前受クレジット `credit-balance` を最大で日割り差額分まで充当し、充当後の即時請求額 `due-now` (`日割り差額 - 充当額`) と、契約適用後に残るクレジット残高を計算します。
   - 日割り差額が `0` 以下の場合: 即時請求額 `due-now` は `0` とし、返金相当分 (`0 - 日割り差額`) が適用後の `credit-balance` に加算されます。
5. **契約変更の適用可否ルール**:
   - 以下のいずれかに該当する場合は変更不可とし、対応する理由文字列を返します:
     - `target-seats < 1` の場合: `"Seats must be at least 1"`
     - `target-plan` が `Starter` かつ `target-seats > 20` の場合: `"Starter plan allows up to 20 seats"`
     - 即時請求額 `due-now > credit-limit` の場合: `"Exceeds credit limit"`
   - いずれにも該当しなければ変更可能です。

### 3. 画面 `Home` に必要なアクション
- `select-target-plan(next: PlanTier)`: `target-plan` を変更し、`status-banner` を `""` にクリアする。
- `change-target-seats(delta: int)`: `target-seats` に `delta` を加算する。ただし結果は最小 `1`、最大 `200` の範囲に収め、`status-banner` を `""` にクリアする。
- `change-remaining-days(delta: int)`: `remaining-days` に `delta` を加算し、最小 `1`、最大 `30` の範囲に収める。
- `toggle-addon(target-code: string)`: 一致する `code` のアドオンの `enabled` を反転し、`status-banner` を `""` にクリアする。
- `apply-change()`:
  - 変更不可の場合は契約状態を変更せず、`status-banner` に上記の理由文字列をセットする。
  - 変更可能な場合は、`current-plan` を `target-plan` に、`current-seats` を `target-seats` に、`credit-balance` を精算後の新しいクレジット残高に更新し、さらに新しい `current-plan` が `Enterprise` 以外になった場合は `enterprise-only` が真のアドオンの `enabled` をすべて偽に更新した上で、`status-banner` を `"Applied"` にセットする。

### 4. 画面 `Home` に必須のUI構造とノードID
複数セクションからなるダッシュボードUIを構築し、以下のノードIDと表示形式を必ず含めてください:
- プラン選択タブボタン3つ (それぞれ `target-plan` と一致するときに有効になる `selected` コンポーネント状態を持つこと):
  - `id: "plan_starter_btn"`, `id: "plan_growth_btn"`, `id: "plan_enterprise_btn"`
- KPI・見積サマリ表示テキスト:
  - `id: "current_mrr_text"`: 値が `"Current MRR: <現行契約の月額>"`
  - `id: "target_mrr_text"`: 値が `"Target MRR: <変更後契約の月額>"`
  - `id: "proration_text"`: 値が `"Proration: <日割り差額>"`
  - `id: "due_now_text"`: 値が `"Due Now: <即時請求額>"`
  - `id: "credit_text"`: 値が `"Credit: <現在のcredit-balance>"`
- シート数・残日数操作ボタン:
  - `id: "seats_text"`: 値が `"Seats: <target-seats>"`
  - `id: "seats_minus5_btn"` (`change-target-seats(-5)`), `id: "seats_plus5_btn"` (`change-target-seats(5)`)
  - `id: "days_text"`: 値が `"Days: <remaining-days>/30"`
- アドオン一覧の `for` ループ `id: "addons_list"` (`addons` を反復し、各行から `toggle-addon` を呼べるボタンを配置)
- ステータスメッセージの条件分岐 `if` ノード `id: "banner_switch"` (`status-banner` が空でないとき `id: "banner_text"` に `status-banner` を表示し、空のときは空の `box` `id: "banner_empty"` を表示)
- 適用ボタン `id: "apply_btn"` (`apply-change` を呼ぶ。変更不可状態のときに有効になる `disabled` コンポーネント状態を持つこと)"###,
    golden_rfl: r###"(app SubscriptionApp
  (tokens
    (color :bg :light "#F8FAFC" :dark "#0F172A")
    (color :surface :light "#FFFFFF" :dark "#1E293B")
    (color :card :light "#F1F5F9" :dark "#334155")
    (color :text :light "#0F172A" :dark "#F8FAFC")
    (color :muted :light "#64748B" :dark "#94A3B8")
    (color :primary :light "#2563EB" :dark "#60A5FA")
    (color :on-accent :light "#FFFFFF" :dark "#0F172A")
    (color :danger :light "#DC2626" :dark "#F87171")
    (color :success :light "#16A34A" :dark "#4ADE80")
    (space :xs 4)
    (space :sm 8)
    (space :md 16)
    (space :lg 24)
    (radius :sm 8)
    (radius :md 12))

  (enum PlanTier Starter Growth Enterprise)

  (record Addon
    (code :string)
    (label :string)
    (monthly-fee :int)
    (enabled :bool)
    (enterprise-only :bool))

  (fn plan-seat-cost [plan PlanTier seats :int] :int
    (match plan
      (case PlanTier/Starter (+ 15000 (* (max 0 (- seats 5)) 2000)))
      (case PlanTier/Growth (+ 45000 (* (max 0 (- seats 10)) 3500)))
      (case PlanTier/Enterprise (+ 120000 (* (max 0 (- seats 25)) 5000)))))

  (fn addon-active-for-plan [addon Addon plan PlanTier] :bool
    (and (. addon enabled)
         (or (not (. addon enterprise-only))
             (= plan PlanTier/Enterprise))))

  (fn addons-mrr [addons (list Addon) plan PlanTier] :int
    (fold addons 0
      (fn [acc a]
        (if (addon-active-for-plan a plan)
          (+ acc (. a monthly-fee))
          acc))))

  (fn total-mrr [plan PlanTier seats :int addons (list Addon)] :int
    (+ (plan-seat-cost plan seats) (addons-mrr addons plan)))

  (fn proration-delta [cur-plan PlanTier cur-seats :int tgt-plan PlanTier tgt-seats :int addons (list Addon) days :int] :int
    (let [diff (- (total-mrr tgt-plan tgt-seats addons)
                  (total-mrr cur-plan cur-seats addons))]
      (/ (* diff days) 30)))

  (fn calc-due-now [delta :int credit :int] :int
    (if (> delta 0)
      (- delta (min credit delta))
      0))

  (fn calc-next-credit [delta :int credit :int] :int
    (if (> delta 0)
      (- credit (min credit delta))
      (+ credit (- 0 delta))))

  (fn validation-error [tgt-plan PlanTier tgt-seats :int due-now :int limit :int] :string
    (if (< tgt-seats 1)
      "Seats must be at least 1"
      (if (and (= tgt-plan PlanTier/Starter) (> tgt-seats 20))
        "Starter plan allows up to 20 seats"
        (if (> due-now limit)
          "Exceeds credit limit"
          ""))))

  (screen Home
    (state current-plan PlanTier PlanTier/Growth)
    (state target-plan PlanTier PlanTier/Enterprise)
    (state current-seats :int 12)
    (state target-seats :int 20)
    (state remaining-days :int 15)
    (state credit-balance :int 25000)
    (state credit-limit :int 120000)
    (state addons (list Addon)
      [(Addon :code "SSO" :label "SAML SSO" :monthly-fee 18000 :enabled true :enterprise-only false)
       (Addon :code "AUDIT" :label "Audit Log" :monthly-fee 30000 :enabled true :enterprise-only true)
       (Addon :code "AI" :label "AI Copilot" :monthly-fee 24000 :enabled false :enterprise-only false)])
    (state status-banner :string "")

    (action select-target-plan [next PlanTier]
      (do
        (set! target-plan next)
        (set! status-banner "")))

    (action change-target-seats [delta :int]
      (do
        (set! target-seats (clamp (+ target-seats delta) 1 200))
        (set! status-banner "")))

    (action change-remaining-days [delta :int]
      (set! remaining-days (clamp (+ remaining-days delta) 1 30)))

    (action toggle-addon [target-code :string]
      (do
        (set! addons
          (map addons
            (fn [a]
              (if (= (. a code) target-code)
                (with a :enabled (not (. a enabled)))
                a))))
        (set! status-banner "")))

    (action apply-change []
      (let [delta (proration-delta current-plan current-seats target-plan target-seats addons remaining-days)
            due (calc-due-now delta credit-balance)
            err-msg (validation-error target-plan target-seats due credit-limit)]
        (if (not (empty? err-msg))
          (set! status-banner err-msg)
          (let [next-credit (calc-next-credit delta credit-balance)
                next-addons (if (= target-plan PlanTier/Enterprise)
                              addons
                              (map addons (fn [a] (if (. a enterprise-only) (with a :enabled false) a))))]
            (do
              (set! current-plan target-plan)
              (set! current-seats target-seats)
              (set! credit-balance next-credit)
              (set! addons next-addons)
              (set! status-banner "Applied"))))))

    (view
      (vstack :id "sub_root" :gap :space/md :padding :space/lg :bg :color/bg :width 560
        (hstack :id "header_bar" :gap :space/md
          (text :id "header_title" :value "Subscription Simulator" :size 22 :weight :bold :color :color/text)
          (text :id "credit_text" :value (str "Credit: " credit-balance) :size 15 :weight :semibold :color :color/primary))
        (if :id "banner_switch" (not (empty? status-banner))
          (box :id "banner_card" :padding :space/sm :bg :color/card :radius :radius/sm
            (text :id "banner_text" :value status-banner :size 14 :weight :medium :color :color/text))
          (box :id "banner_empty" :height 0))
        (hstack :id "plan_tabs" :gap :space/sm
          (button :id "plan_starter_btn" :label "Starter" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call select-target-plan PlanTier/Starter)
            (when :selected (= target-plan PlanTier/Starter) :bg :color/primary :color :color/on-accent))
          (button :id "plan_growth_btn" :label "Growth" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call select-target-plan PlanTier/Growth)
            (when :selected (= target-plan PlanTier/Growth) :bg :color/primary :color :color/on-accent))
          (button :id "plan_enterprise_btn" :label "Enterprise" :bg :color/surface :color :color/text :radius :radius/md
                  :on-tap (call select-target-plan PlanTier/Enterprise)
            (when :selected (= target-plan PlanTier/Enterprise) :bg :color/primary :color :color/on-accent)))
        (vstack :id "kpi_grid" :gap :space/sm :padding :space/md :bg :color/surface :radius :radius/md
          (hstack :id "mrr_row" :gap :space/md
            (text :id "current_mrr_text" :value (str "Current MRR: " (total-mrr current-plan current-seats addons)) :size 15 :color :color/text)
            (text :id "target_mrr_text" :value (str "Target MRR: " (total-mrr target-plan target-seats addons)) :size 15 :weight :semibold :color :color/primary))
          (hstack :id "settlement_row" :gap :space/md
            (text :id "proration_text" :value (str "Proration: " (proration-delta current-plan current-seats target-plan target-seats addons remaining-days)) :size 15 :color :color/text)
            (text :id "due_now_text" :value (str "Due Now: " (calc-due-now (proration-delta current-plan current-seats target-plan target-seats addons remaining-days) credit-balance)) :size 16 :weight :bold :color :color/danger)))
        (hstack :id "controls_bar" :gap :space/md
          (hstack :id "seats_group" :gap :space/xs
            (text :id "seats_text" :value (str "Seats: " target-seats) :size 14 :color :color/text)
            (button :id "seats_minus5_btn" :label "-5" :bg :color/card :color :color/text :radius :radius/sm :on-tap (call change-target-seats -5))
            (button :id "seats_plus5_btn" :label "+5" :bg :color/card :color :color/text :radius :radius/sm :on-tap (call change-target-seats 5)))
          (hstack :id "days_group" :gap :space/xs
            (text :id "days_text" :value (str "Days: " remaining-days "/30") :size 14 :color :color/text)
            (button :id "days_minus5_btn" :label "-5d" :bg :color/card :color :color/text :radius :radius/sm :on-tap (call change-remaining-days -5))
            (button :id "days_plus5_btn" :label "+5d" :bg :color/card :color :color/text :radius :radius/sm :on-tap (call change-remaining-days 5))))
        (vstack :id "addons_section" :gap :space/sm
          (for :id "addons_list" [addon addons] :key (. addon code)
            (hstack :id "addon_row" :gap :space/sm :padding :space/sm :bg :color/surface :radius :radius/sm
              (text :id "addon_label" :value (str (. addon label) " (" (. addon monthly-fee) ")") :size 14 :color :color/text :width 280)
              (button :id "addon_toggle_btn" :label (if (. addon enabled) "Enabled" "Disabled") :bg :color/card :color :color/text :radius :radius/sm
                      :on-tap (call toggle-addon (. addon code))))))
        (button :id "apply_btn" :label "Apply Plan Change" :bg :color/primary :color :color/on-accent :radius :radius/md
                :on-tap (call apply-change)
          (when :disabled (not (empty? (validation-error target-plan target-seats (calc-due-now (proration-delta current-plan current-seats target-plan target-seats addons remaining-days) credit-balance) credit-limit)))
                :bg :color/card :color :color/muted))))))
"###,
};

async fn check_task_6_subscription(rt: &mut Runtime) -> Result<usize, String> {
    let host = MockCapabilityHost::new();
    let mut checks = 0usize;

    // Initial:
    // Current: Growth (45000 + (12-10)*3500 = 52000) + SSO (18000; AUDIT is enterprise-only so 0!) = 70000.
    // Target: Enterprise (120000 + 0 for 20<=25 seats) + SSO (18000) + AUDIT (30000) = 168000.
    // Monthly diff = 98000. Remaining 15/30 days -> Proration = 49000.
    // Credit balance = 25000 -> Due Now = 24000.
    assert_eq_val(
        node_string_prop(rt, "current_mrr_text", "value")?,
        "Current MRR: 70000".to_string(),
        "initial current_mrr_text (AUDIT excluded on Growth)",
    )?;
    assert_eq_val(
        node_string_prop(rt, "target_mrr_text", "value")?,
        "Target MRR: 168000".to_string(),
        "initial target_mrr_text",
    )?;
    assert_eq_val(
        node_string_prop(rt, "proration_text", "value")?,
        "Proration: 49000".to_string(),
        "initial proration_text",
    )?;
    assert_eq_val(
        node_string_prop(rt, "due_now_text", "value")?,
        "Due Now: 24000".to_string(),
        "initial due_now_text",
    )?;
    assert_eq_val(
        node_state_active(rt, "plan_enterprise_btn", "selected")?,
        true,
        "enterprise tab selected initially",
    )?;
    assert_eq_val(
        node_state_active(rt, "apply_btn", "disabled")?,
        false,
        "apply_btn enabled initially",
    )?;
    checks += 6;

    // Starter with 25 seats -> invalid ("Starter plan allows up to 20 seats") & apply_btn disabled
    rt.dispatch_action(
        "select-target-plan",
        &[RuntimeValue::enum_unit("PlanTier", "Starter")],
        &host,
    )
    .await
    .map_err(|e| e.to_string())?;
    rt.dispatch_action("change-target-seats", &[RuntimeValue::Int(5)], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_state_active(rt, "apply_btn", "disabled")?,
        true,
        "apply_btn disabled on Starter > 20 seats",
    )?;
    rt.dispatch_action("apply-change", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "banner_text", "value")?,
        "Starter plan allows up to 20 seats".to_string(),
        "starter seat limit error banner",
    )?;
    checks += 2;

    // Switch back to Enterprise, seats=25 -> Target MRR = 168000, apply-change!
    // Credit 25000 consumed -> Credit: 0, Current MRR becomes 168000, banner = "Applied"
    rt.dispatch_action(
        "select-target-plan",
        &[RuntimeValue::enum_unit("PlanTier", "Enterprise")],
        &host,
    )
    .await
    .map_err(|e| e.to_string())?;
    rt.dispatch_action("apply-change", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "banner_text", "value")?,
        "Applied".to_string(),
        "banner_text Applied",
    )?;
    assert_eq_val(
        node_string_prop(rt, "current_mrr_text", "value")?,
        "Current MRR: 168000".to_string(),
        "current_mrr_text after apply",
    )?;
    assert_eq_val(
        node_string_prop(rt, "credit_text", "value")?,
        "Credit: 0".to_string(),
        "credit consumed to 0",
    )?;
    checks += 3;

    // Downgrade from Enterprise (25 seats, MRR 168000) to Growth (15 seats: 45000 + 5*3500 + SSO 18000 = 80500)
    // Diff = -87500 -> 15/30 days => Proration = -43750, Due Now = 0, next credit = 43750, and AUDIT disabled!
    rt.dispatch_action(
        "select-target-plan",
        &[RuntimeValue::enum_unit("PlanTier", "Growth")],
        &host,
    )
    .await
    .map_err(|e| e.to_string())?;
    rt.dispatch_action("change-target-seats", &[RuntimeValue::Int(-10)], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "proration_text", "value")?,
        "Proration: -43750".to_string(),
        "negative proration on downgrade",
    )?;
    assert_eq_val(
        node_string_prop(rt, "due_now_text", "value")?,
        "Due Now: 0".to_string(),
        "due now 0 on downgrade",
    )?;
    rt.dispatch_action("apply-change", &[], &host)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq_val(
        node_string_prop(rt, "credit_text", "value")?,
        "Credit: 43750".to_string(),
        "refund added to credit balance on downgrade",
    )?;
    checks += 3;

    Ok(checks)
}
