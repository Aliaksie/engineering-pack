package com.acme.shop;

import org.springframework.context.annotation.Profile;
import org.springframework.stereotype.Component;

@Profile("file")
@Component
public class FileStore implements Store {
    private final Db db = new Db(new Writer());

    @Override
    public void save(String sku) {
        db.save(sku);
    }

    @Override
    public void save(int quantity) {
        System.out.println("file " + quantity);
    }
}
