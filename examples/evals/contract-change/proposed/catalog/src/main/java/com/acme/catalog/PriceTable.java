package com.acme.catalog;

import java.util.Map;

public final class PriceTable implements PriceSource {
    private final Map<String, Long> cents;

    public PriceTable(Map<String, Long> cents) {
        this.cents = Map.copyOf(cents);
    }

    @Override
    public long priceOf(String sku, String currency) {
        if (!currency.equals("USD")) {
            throw new IllegalArgumentException("no price in " + currency);
        }
        Long price = cents.get(sku);
        if (price == null) {
            throw new IllegalArgumentException("unknown article " + sku);
        }
        return price;
    }
}
