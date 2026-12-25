package com.acme.shop;

import com.acme.catalog.PriceSource;
import com.acme.catalog.PriceTable;
import java.util.List;
import java.util.Map;

/** Run with `java`: no test framework, so the build needs only a JDK. */
public final class CheckoutTest {
    public static void main(String[] args) {
        PriceSource prices = new PriceTable(Map.of("mug", 1200L, "tea", 450L));
        CartTotals totals = new CartTotals(prices);
        Checkout checkout = new Checkout(totals);
        String receipt = checkout.receipt(List.of("mug", "tea"));
        if (!receipt.equals("Total: 1650 cents")) {
            throw new AssertionError(receipt);
        }
        System.out.println("1 test passed");
    }
}
