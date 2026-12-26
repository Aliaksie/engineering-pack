import com.acme.catalog.PriceSource;
import com.acme.catalog.PriceTable;
import java.util.Map;

/** A caller of the old method and one of the new: a compatible contract serves both. */
public final class BothCallers {
    public static void main(String[] args) {
        PriceSource prices = new PriceTable(Map.of("mug", 1200L));
        long before = prices.priceOf("mug");
        long after = prices.priceOf("mug", "USD");
        if (before != 1200L || after != 1200L) {
            throw new AssertionError(before + " and " + after);
        }
        System.out.println("both callers served");
    }
}
