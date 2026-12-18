package com.acme.archive;

public class Archiver {
    private final Store store;

    public Archiver(Store store) {
        this.store = store;
    }

    public void archive(String sku) {
        store.save("archived");
    }
}
