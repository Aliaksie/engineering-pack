package com.acme.shop;

import org.springframework.context.annotation.Primary;
import org.springframework.context.annotation.Profile;
import org.springframework.stereotype.Component;

@Primary
@Profile("memory")
@Component
public class MemoryStore implements Store {
    @Override
    public void save(String sku) {
        System.out.println("memory " + sku);
    }

    @Override
    public void save(int quantity) {
        System.out.println("memory " + quantity);
    }
}
