package com.acme.web;

import com.acme.shop.Store;

public class StoreController {
    private final Store store;

    public StoreController(Store store) {
        this.store = store;
    }

    public void put(Store override) {
        store.save("sku");
        override.save(7);
    }
}
