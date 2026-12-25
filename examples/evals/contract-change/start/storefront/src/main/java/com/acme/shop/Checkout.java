package com.acme.shop;

import java.util.List;

public final class Checkout {
    private final CartTotals totals;

    public Checkout(CartTotals totals) {
        this.totals = totals;
    }

    public String receipt(List<String> skus) {
        return "Total: " + totals.totalOf(skus) + " cents";
    }
}
