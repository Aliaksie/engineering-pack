package com.acme.shop;

public class FileStore implements Store {
    @Override
    public void save(String sku) {
        System.out.println("file " + sku);
    }

    @Override
    public void save(int quantity) {
        System.out.println("file " + quantity);
    }
}
