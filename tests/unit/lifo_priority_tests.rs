//! LIFO time priority within a price level (`QueuePriority::Lifo`), through
//! the public `OrderBook` API.
//!
//! Price priority across levels is unchanged; within a level the freshest
//! resting quote fills first. Any real amendment (quantity up or down, a
//! price change, a replace) refreshes the quote to the front; an unchanged
//! amend keeps its place. The default book stays FIFO.

use orderbook_rs::{OrderBook, QueuePriority};
use pricelevel::{Id, MatchResult, OrderUpdate, Price, Quantity, Side, TimeInForce};

const PRICE: u128 = 101_125;
const TAKER_ID: u64 = 9_999;

fn lifo_book() -> OrderBook<()> {
    OrderBook::<()>::with_queue_priority("MUNI", QueuePriority::Lifo)
}

fn add_ask(book: &OrderBook<()>, id: u64, price: u128, quantity: u64) {
    book.add_limit_order(
        Id::from_u64(id),
        price,
        quantity,
        Side::Sell,
        TimeInForce::Gtc,
        None,
    )
    .expect("order admitted");
}

fn maker_ids(result: &MatchResult) -> Vec<u64> {
    result
        .trades()
        .as_vec()
        .iter()
        .map(|t| t.maker_order_id())
        .map(|id| {
            (1..=100)
                .find(|&i| Id::from_u64(i) == id)
                .expect("maker id in fixture range")
        })
        .collect()
}

fn buy(book: &OrderBook<()>, quantity: u64) -> MatchResult {
    book.submit_market_order(Id::from_u64(TAKER_ID), quantity, Side::Buy)
        .expect("market order")
}

fn update(book: &OrderBook<()>, update: OrderUpdate) {
    book.update_order(update).expect("update accepted");
}

#[test]
fn default_book_is_fifo() {
    let book = OrderBook::<()>::new("MUNI");
    assert_eq!(book.queue_priority(), QueuePriority::Fifo);
    for id in 1..=3 {
        add_ask(&book, id, PRICE, 10);
    }
    assert_eq!(maker_ids(&buy(&book, 30)), vec![1, 2, 3]);
}

#[test]
fn lifo_fills_freshest_quote_first() {
    let book = lifo_book();
    assert_eq!(book.queue_priority(), QueuePriority::Lifo);
    for id in 1..=3 {
        add_ask(&book, id, PRICE, 10);
    }
    assert_eq!(maker_ids(&buy(&book, 30)), vec![3, 2, 1]);
}

#[test]
fn lifo_keeps_price_priority_across_levels() {
    let book = lifo_book();
    add_ask(&book, 1, PRICE, 10);
    add_ask(&book, 2, PRICE + 125, 10); // worse offer, but newer
    add_ask(&book, 3, PRICE, 10);
    assert_eq!(maker_ids(&buy(&book, 30)), vec![3, 1, 2]);
}

#[test]
fn lifo_ioc_taker_hits_freshest_quote() {
    let book = lifo_book();
    add_ask(&book, 1, PRICE, 10);
    add_ask(&book, 2, PRICE, 10);
    let _ = book.add_limit_order(
        Id::from_u64(TAKER_ID),
        PRICE,
        15,
        Side::Buy,
        TimeInForce::Ioc,
        None,
    );
    // The fresher quote (2) is filled in full; the older one keeps 5.
    assert!(book.get_order(Id::from_u64(2)).is_none());
    let older = book.get_order(Id::from_u64(1)).expect("older quote rests");
    assert_eq!(older.visible_quantity().as_u64(), 5);
    assert!(book.get_order(Id::from_u64(TAKER_ID)).is_none());
}

#[test]
fn lifo_quantity_decrease_refreshes_to_front() {
    let book = lifo_book();
    for id in 1..=3 {
        add_ask(&book, id, PRICE, 10);
    }
    update(
        &book,
        OrderUpdate::UpdateQuantity {
            order_id: Id::from_u64(1),
            new_quantity: Quantity::new(5),
        },
    );
    assert_eq!(maker_ids(&buy(&book, 25)), vec![1, 3, 2]);
}

#[test]
fn lifo_quantity_increase_refreshes_to_front() {
    let book = lifo_book();
    for id in 1..=3 {
        add_ask(&book, id, PRICE, 10);
    }
    update(
        &book,
        OrderUpdate::UpdateQuantity {
            order_id: Id::from_u64(2),
            new_quantity: Quantity::new(20),
        },
    );
    assert_eq!(maker_ids(&buy(&book, 40)), vec![2, 3, 1]);
}

#[test]
fn lifo_unchanged_quantity_keeps_place() {
    let book = lifo_book();
    for id in 1..=3 {
        add_ask(&book, id, PRICE, 10);
    }
    let _ = book.update_order(OrderUpdate::UpdateQuantity {
        order_id: Id::from_u64(1),
        new_quantity: Quantity::new(10),
    });
    assert_eq!(maker_ids(&buy(&book, 30)), vec![3, 2, 1]);
}

#[test]
fn lifo_price_change_enters_new_level_at_front() {
    let book = lifo_book();
    add_ask(&book, 1, PRICE, 10);
    add_ask(&book, 2, PRICE, 10);
    add_ask(&book, 3, PRICE + 125, 10);
    update(
        &book,
        OrderUpdate::UpdatePrice {
            order_id: Id::from_u64(3),
            new_price: Price::new(PRICE),
        },
    );
    assert_eq!(maker_ids(&buy(&book, 30)), vec![3, 2, 1]);
}

#[test]
fn lifo_replace_refreshes_to_front() {
    let book = lifo_book();
    for id in 1..=3 {
        add_ask(&book, id, PRICE, 10);
    }
    update(
        &book,
        OrderUpdate::Replace {
            order_id: Id::from_u64(1),
            price: Price::new(PRICE),
            quantity: Quantity::new(10),
            side: Side::Sell,
        },
    );
    assert_eq!(maker_ids(&buy(&book, 30)), vec![1, 3, 2]);
}

#[test]
fn lifo_snapshot_restore_keeps_order() {
    let book = lifo_book();
    for id in 1..=3 {
        add_ask(&book, id, PRICE, 10);
    }
    update(
        &book,
        OrderUpdate::UpdateQuantity {
            order_id: Id::from_u64(1),
            new_quantity: Quantity::new(7),
        },
    ); // queue now 1, 3, 2
    let package = book.create_snapshot_package(10).expect("snapshot");

    let mut restored = lifo_book();
    restored
        .restore_from_snapshot_package(package)
        .expect("restore");
    add_ask(&restored, 4, PRICE, 10);
    assert_eq!(maker_ids(&buy(&restored, 37)), vec![4, 1, 3, 2]);
}

#[test]
fn set_queue_priority_only_on_empty_book() {
    let mut book = OrderBook::<()>::new("MUNI");
    book.set_queue_priority(QueuePriority::Lifo)
        .expect("empty book accepts");
    assert_eq!(book.queue_priority(), QueuePriority::Lifo);
    add_ask(&book, 1, PRICE, 10);
    assert!(book.set_queue_priority(QueuePriority::Fifo).is_err());
    assert_eq!(book.queue_priority(), QueuePriority::Lifo);
}
