package com.acme.shop;

public class Restock {
    private final Store store;
    private final Ledger ledger;
    private final Cart cart = new Cart();
    private final com.acme.archive.Store archive;
    private final OrderRepository orders;

    public Restock(Store store, Ledger ledger, com.acme.archive.Store archive, OrderRepository orders) {
        this.store = store;
        this.ledger = ledger;
        this.archive = archive;
        this.orders = orders;
    }

    public void restock(String sku) {
        store.save("sku");
        store.save(42);
        store.save(sku);
        ledger.record(sku);
        cart.save(sku);
        archive.save("old");
        orders.findBySku(sku);
        backup.save("copy");
        current().save("next");
    }

    private Store current() {
        return store;
    }
}
