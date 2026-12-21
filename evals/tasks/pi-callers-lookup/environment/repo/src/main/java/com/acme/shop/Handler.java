package com.acme.shop;

public class Handler {
    private final Store store;

    public Handler(Store store) {
        this.store = store;
    }

    public void handle() {
        store.save("order");
    }
}
