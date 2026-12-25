package com.acme.shop;

import com.acme.catalog.PriceSource;
import java.util.List;

public final class CartTotals {
    private final PriceSource prices;

    public CartTotals(PriceSource prices) {
        this.prices = prices;
    }

    public long totalOf(List<String> skus) {
        long total = 0;
        for (String sku : skus) {
            total += prices.priceOf(sku);
        }
        return total;
    }
}
